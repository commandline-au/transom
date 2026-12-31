# Server roles

Transom can serve other computers (design 8; roadmap step 12). Each role is
**off until switched on**, runs as **its own account** in the `servers`
resource group (throttled while a game runs, `system-ini.md` [gamemode]),
and the firewall opens **only its ports, only while it is on**
(`transom firewall` says why each port is open).

| Role | Software | Status |
|---|---|---|
| Web | Caddy | done (2026-11-19) |
| File sharing | Samba + transom-wsd | done (2026-11-19) |
| Media | Jellyfin, installed when asked for | done (2026-11-19) |
| Freelancer server | the Freelancer remake's own server, natively | done (2026-11-19) |
| StepHub | the Step family's server (programs, data, dashboards for a business), installed when asked for | done (2026-11-25) |
| Other game servers | any Linux dedicated server, described in the settings | done (2026-11-19) |
| Remote desktop | RDP for one person at a time (`remote.md`) | done (2026-11-20) |

## The Server profile

The installer (roadmap step 13) will ask for **Desktop, Server or Both**,
and simply writes settings (design 8). A server has no desktop and none of
the desktop's services, and the roles it serves switched on:

```ini
[roles.desktop]
enabled = no

[startup]
seatd = no
bluetooth = no
printing = no
discovery = no
web = yes
```

It then boots with no compositor, no seat service, no sound and no desktop
programs; every console keeps text sign-in, and SSH (`sshd = yes`) is the
usual way in. In the test VM it uses about **250 MB** once started, against
about 325 MB for a fresh desktop. Test: `server-headless`.

- **"Both"** is the Desktop profile with roles switched on: the desktop
  stays, and Game Mode throttles the roles while a game runs.
- **Turning a desktop service off is up to the profile**: `enabled = no`
  alone stops the desktop but not seatd, Bluetooth, printing or discovery,
  which a server that prints or uses Bluetooth may still want.

## File sharing

**Samba** shares folders with Windows (and Macs, Linux and Sonos) on the
**home network only**, the way Windows' own file sharing does. Two kinds of
share:

- **Public**, for anyone on the home network, read only, without signing
  in: the Public folder (**`C:\Users\Public`**, `/users/Public`), where any
  account may put files to share.
- **Each person's own folder**, only for them, read and write, once they
  set a **sharing password** (`transom sharing on`). Windows signs in to
  `\\NAME\person` as that person, with the sharing password. AppData,
  Settings and hidden files don't show.

To switch it on (as an administrator):

```
transom admin config set startup files yes
```

It starts with the computer from then on (or now: `transom service restart
generate`, `transom service restart firewall`, `transom service start
files`). Then, as each person who wants their folder shared:

```
transom sharing on        asks for your Transom password, then a new sharing password
transom sharing           whether file sharing and your share are on, and their names
transom sharing off       your folder is no longer shared
```

| Setting (`[roles.files]`) | Meaning |
|---|---|
| `public` | share the Public folder with everyone on the home network (`yes` by default) |
| `workgroup` | the Windows workgroup it shows in (`WORKGROUP`, as Windows') |

The computer shows in **Windows' Network view** under its name (the host
name, in capitals, at most 15 characters): Transom answers Windows'
WS-Discovery questions itself (transom-wsd, as its own account `wsd`,
part of the `files` service). It joins the discovery group on each network
as the network appears, so a computer whose address comes later (a slow
DHCP server, Wi-Fi joined after start-up, a second network card) still
shows within about 5 seconds; until 2026-11-20 it joined once, at start,
and a computer started before its network never showed. Samba's settings are written at every start
(`/run/transom/generated/smb.conf`). Samba runs as root, as it must to act
as each person, but sandboxed: it can read the system and people's
folders, and change only those folders and its own state (hardening.md).
The firewall opens tcp/445 (SMB) and udp/3702 and tcp/5357 (discovery),
for private and link-local addresses only.

Test: `role-files`.

### Quirks and limits

- **The sharing password isn't the Transom password**, and can't be:
  Windows file sharing checks passwords in a way (NTLM) that makes Samba
  keep each one as an unsalted hash, which works as the password itself if
  stolen. It is kept in `/config/samba/smbpasswd`, readable by root only;
  removing an account removes its sharing password.
- **The live session can't share its folder** (it has no password); the
  Public folder is shared without one.
- **Home network only, by address**: a computer reaching Transom through a
  VPN with a private address counts as the home network; one reaching it
  from the internet (a router forwarding port 445) doesn't.
- **SMB 2 and 3 only**: very old devices that speak only SMB 1 (Windows XP,
  some old media players and printers' scan-to-folder) can't connect.
- **No printers are shared** (printing shares go through CUPS and IPP:
  `hardware.md`), no other folders than these two kinds yet, and no
  Active Directory or domain sign-in.
- **Not found by name before Windows 10** (Windows 7 and 8 looked by
  NetBIOS, which Transom doesn't answer): type `\\192.168.x.y` there.
- **Macs** find it by typing `smb://NAME.local` in Finder's Connect to
  Server (no Bonjour announcement yet).

## Media server

**Jellyfin** streams the home's videos, music and photos to TVs, phones,
tablets and other computers on the home network (its apps, or a browser).
It isn't on the Transom disc: it is about 400 MB once unpacked, so it is
downloaded when you ask for it, Jellyfin's own Linux build with its own
.NET (nothing of .NET is added to Transom) and its ffmpeg, pinned to the
versions Transom was tested with (each checked against its SHA-256). As an
administrator:

```
transom admin media install                 downloads them from jellyfin.org (about 150 MB)
transom admin media install /volumes/E/jf   or from a folder with the same two files (no internet)
transom admin config set startup media yes
transom service start media
```

Then open **http://NAME:8096** from a browser on the home network (NAME is
the computer's name) and follow Jellyfin's own setup: an account, and the
folders it shares as libraries (the Public folder's Videos, Music and
Pictures, people's folders, other drives).

It runs as its own account (`jellyfin`), keeps its program and ffmpeg in
`/data/roles/media` (owned by root) and its database, pictures and cache in
`/data/roles/media/state`. It is sandboxed: it may read people's folders
and other drives, as far as their permissions let an account that isn't
theirs (the Public folder is readable by all), and change only its state.
The firewall opens tcp/8096 (its web page and apps) and udp/7359 (how its
apps find it) for the home network only. About 210 MB in use while idle
in the test VM. Test: `role-media`.

### Quirks and limits

- **It needs 2.5 GB free on the data disk**: Jellyfin won't start with
  less than 2 GB free for its data; installing checks first.
- **Libraries are set in Jellyfin**, not in Transom's settings, and only
  folders its account can read show: a person's own folders are private
  unless they make them readable (`chmod o+rx`), so shared media is best
  kept in the Public folder.
- **Its port is fixed at 8096** (set in Jellyfin's own settings it would
  need the firewall changed by hand).
- **No hardware transcoding yet**: ffmpeg converts video on the processor
  (the GPU's encoder is for step 15, on real hardware).
- **Updates come with Transom**: a newer Jellyfin is a newer pinned
  version in a Transom update; run `transom admin media install` again.
- **Home network only**, as the other roles.

## Freelancer server

The **Freelancer remake's dedicated server** (LLServer), its Linux build,
runs natively: no Wine, its own account (`freelancer`), home network only.
The game itself runs in a bottle (`compatibility.md`); Windows PCs on the
network join it too, and a Linux server and the Windows game agree on the
gameplay check (the same fingerprint from the same data).

It isn't part of Transom: it is made from the remake, with your own game
data, on the PC that builds the game (`build-linux-server.cmd` there makes
a `freelancer-server` folder, about 1 GB). Copy that folder to Transom (a
USB stick, or your shared folder from Windows: `\\TRANSOM\you`), then, as
an administrator:

```
transom admin freelancer install /users/you/freelancer-server
transom admin config set startup freelancer yes
transom service start freelancer
```

Installing again (a newer build) replaces the program and data and keeps
the players' characters; restart the service afterwards.

| Setting (`[roles.freelancer]`) | Meaning |
|---|---|
| `name` | the server's name in players' server lists (`Freelancer on Transom`) |
| `description` | a line shown with it |
| `port` | the game's UDP port (2302, the original game's) |
| `pvp` | player-versus-player: `optional` (each player chooses), `on` or `off` |
| `max_players` | 200 by default |

Transom writes the server's own settings from these at every start
(`/run/transom/generated/freelancer-server.ini`); the remake's other
settings keep their defaults. The program and game data are kept in
`/data/roles/freelancer` (owned by root: the server can't change them), its
database (characters, ships, player bases) in `/data/roles/freelancer/state`.
It is sandboxed: it reads only the system, its program and data, and
changes only its state. The firewall opens the game port and udp/2300 (how
games find servers on the network) for private and link-local addresses
only.

**Console commands** (`admin`, `deadmin`, `ban`, `unban`, `stop`): `transom
admin service send freelancer admin Juni`; the server's log answers
(`transom log freelancer`). Any service with `input = yes` takes console
input this way (`system-ini.md`).

In the test VM it starts in a few seconds and uses about 200 MB with no one
playing. Test: `role-freelancer`.

### Quirks and limits

- **Home network only**: players on the internet can't join, even with a
  router forwarding the port (the firewall only lets private addresses in).
- **Unmodded only for now**: the package carries the base game data and the
  remake's layers, not mods, so players with gameplay mods are refused by
  the gameplay check. A modded server stays on Windows.
- **Needs a data disk** (about 1 GB, plus the players' database).
- **Settings beyond these five** (level limits, upkeep, wingmen, jump
  tunnel and so on) aren't offered yet; the server uses its defaults.
- **No directory server** role: `directory` is always off.
- **`stop` ends the server** until it is started again (`transom service
  start freelancer`); restarting the computer starts it too.

## StepHub

**StepHub** is the server of the Step family (a separate project, at
`D:\apps\Step`): programs in the Step language, server libraries, database
connections, scheduled jobs and StepSight's charts and dashboards for the
people of a business, all in their browsers. It isn't on the Transom disc:
it is a separate product with its own licence, installed from its Linux
package (`stephub-VERSION-linux-x64.tar.gz`, self-contained: nothing of .NET
is added to Transom). Unpack the package on Transom (or copy the unpacked
folder from Windows), then, as an administrator:

```
transom admin stephub install /users/you/stephub-1.0.0-linux-x64
transom admin config set startup stephub yes
transom service start stephub
```

Then open **http://NAME:8642** from a browser on the home network (NAME is
the computer's name): the first visit makes StepHub's first administrator,
whose security portal then has everything else (people, libraries, the
licence). StepHub's own guide is in its package (`docs/stephub.html`, also at
http://NAME:8642/docs).

Installing again (a newer package) replaces the program and keeps the data;
restart the service afterwards.

| Setting (`[roles.stephub]`) | Meaning |
|---|---|
| `port` | its web port (8642) |
| `https` | `yes`: HTTPS too, on `https_port`, with a certificate StepHub makes for itself (browsers warn until told to trust it: StepHub's guide, "HTTPS") |
| `https_port` | 8643 |

Transom writes StepHub's settings file from these at every start
(`/run/transom/generated/stephub.ini`, StepHub's `--settings` format). The
program is kept in `/data/roles/stephub/app` (owned by root: StepHub can't
change itself), everything it stores (accounts, libraries, people's folders,
the audit log) in `/data/roles/stephub/data`: back that folder up. The
firewall opens its port (and the HTTPS port) for the home network only.

**Not in Transom's sandbox.** StepHub runs as its own account (`stephub`)
in the `servers` group, but without Landlock or the strict system call
filter: it keeps people apart itself (a session process per person, with
only what that person may use), and runs PROC PYTHON in bubblewrap, whose
mount namespace both of those forbid. What it can change is still only what
its account owns: its data folder (and folders an administrator gives it).

Each person signed in has a session process of their own, besides
StepHub itself. Test: `role-stephub`.

### Quirks and limits

- **Databases**: SQL Server and Teradata connections work from 2026-12-20,
  when Transom got ICU (Unicode and language data, which both their drivers
  need). StepHub notices it by itself; before, it ran without.
- **ODBC**: Transom has the driver manager (unixODBC), and StepHub's portal
  lists the drivers it finds, but StepHub 1.0 has no ODBC connection to offer
  (its connections are PostgreSQL, MySQL, SQL Server, Oracle and Teradata).
  Drivers are listed in `/data/roles/stephub/odbc/odbcinst.ini` (and data
  sources in `odbc.ini` beside it), made when StepHub is installed. They
  belong to root, as StepHub loads the programs named there, and are kept when
  StepHub is installed again. `/etc/odbcinst.ini` can't be changed on Transom.
  To try a driver: `ODBCSYSINI=/data/roles/stephub/odbc isql -v -k "DRIVER=..."`.
- **Shares** (folders StepHub offers to programs) must be folders the
  `stephub` account can read (or write): a drive under `/volumes`, or a
  folder made for it. People's own Transom folders are private.
- **Needs a data disk** (the program is about 1.3 GB with its Python, and
  its data grows with its libraries).
- **PROC PYTHON needs an x86-64-v2 processor** (most made since 2009: SSE4.2
  and POPCNT): its packages (NumPy) refuse older ones. In a virtual machine,
  give it the host's processor model, not a basic one such as QEMU's
  `qemu64`.
- **Home network only**, as the other roles; for people elsewhere, put it
  behind a VPN.
- **The appliance**: a ready-made Transom virtual machine with StepHub
  installed, for Hyper-V and VirtualBox, is made on a leaner image without the
  desktop, in a project of its own (`docs/images.md`).

## Game servers

Any game's **Linux dedicated server** can run as a role: Transom gives it
an account (`gameservers`), a sandbox (its own folder), the system call
filter, a console you can send commands to, and ports for the home network
only. Copy the server's files to Transom, then, as an administrator:

```
transom admin gameserver install valheim /users/you/valheim-server
```

and describe it in `/config/system.ini` (or Settings, Startup, to switch
it on):

```ini
[gameservers.valheim]
description = The family world
exec = ./valheim_server.x86_64 -name Home -port 2456 -world Home -password secret
ports = udp/2456-2458
enabled = yes
```

| Setting (`[gameservers.NAME]`) | Meaning |
|---|---|
| `exec` | the command, run in the server's folder (`./program arguments`) |
| `ports` | what players connect to, like `udp/27015, tcp/27015` (1024 and up), opened for the home network while it runs |
| `folder` | where its files are (`/data/gameservers/NAME` by default; `install` puts them there) |
| `enabled` | start it with the computer (`no` by default); `transom service start gs-NAME` starts it now |
| `memory_max` | the most memory it may use, like `4G` |
| `description` | a line for `transom gameservers` and Task Manager |

It runs as the service **gs-NAME**: `transom log gs-NAME` shows its output,
`transom admin service send gs-NAME TEXT` types a line on its console
(`save`, `kick NAME` ...), and Task Manager and `transom service` stop and
start it. `transom gameservers` lists them. It is in the `servers` group,
so Game Mode throttles it while you play. Test: `gameserver`.

### Quirks and limits

- **Linux servers only**: a Windows-only server goes in a bottle as other
  Windows programs do (no console pipe or role).
- **64-bit only**: Transom has no 32-bit libraries, and SteamCMD (which
  fetches many servers) is 32-bit, so download servers on another computer
  for now (or with their own 64-bit tools).
- **It can write only its own folder**: saves and settings must live
  there, which is where most servers keep them anyway.
- **One account for all game servers**: their folders are each other's to
  read.
- **Home network only**, as the other roles.

## Web

**Caddy** serves a folder's files: a family photo page, documentation, a
small site. By default the folder is **`C:\Users\Public\Website`**
(`/users/Public/Website`), where any account may put files.

To switch it on (as an administrator):

```
transom admin config set startup web yes
transom admin config set roles.web domain example.com     (optional)
```

It starts with the computer from then on (or now: `transom service restart
generate`, `transom service restart firewall`, `transom service start
web`).

| Setting (`[roles.web]`) | Meaning |
|---|---|
| `folder` | the site's files; a full path (`/users/Public/Website` by default) |
| `domain` | the site's domain name, if it has one that points to this computer: Caddy gets it a certificate (Let's Encrypt) and renews it, and serves HTTPS on ports 80 and 443 |
| `port` | without a domain, the port for plain HTTP (80 by default) |
| `pages`, `session_minutes`, `page_seconds` | Quill Server Pages: the folder's `.qsp` pages run (qsp.md) |

Caddy's configuration is written from these settings at every start
(`/run/transom/generated/Caddyfile`); its certificates and state are kept
on the data disk (`/data/roles/web`; in memory without one). It runs as the
account `web`, which may use ports below 1024 and nothing else of root's
(the service setting `capabilities = net_bind_service`), and it is
sandboxed: it can read only the system's programs and settings and the
site's folder, and change only its own state (hardening.md). A link in the
site to a file elsewhere isn't served.

Test: `role-web`.

### Quirks and limits

- **HTTPS needs a domain** that points to this computer, with ports 80 and
  443 reachable from the internet (a router forwarding them): Caddy proves
  the domain to Let's Encrypt over them. Without a domain, the site is
  plain HTTP on the local network.
- **Files, and pages written in Quill**: Quill Server Pages (`pages =
  yes`, qsp.md) run `.qsp` pages, as classic ASP; no PHP or other
  programs, and no reverse proxy to another service yet (Caddy can, but
  `[roles.web]` has no setting for it). `.qsp` and `.inc` files and the
  `App_Data` folder are never served as files, pages on or off.
- **Changes take effect at the next start** (or after restarting
  `generate`, `firewall` and `web`, as above).
- **Anyone signed in can change the site**: the default folder is the
  Public one; point `folder` elsewhere to limit it.
