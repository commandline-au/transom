# system.ini and the transom command

Transom's system settings live in one INI file, in the format described in
`ini-format.md`. This page lists every setting that roadmap step 3 acts on,
the `transom` command, and the quirks and limits that come with them.

## Where settings come from

| File | What it is |
|---|---|
| `/usr/lib/transom/defaults/system.ini` | Built-in settings, part of the read-only system. Updates replace it. |
| `/config/system.ini` | Your changes. Put only the settings you want to differ, under their `[section]`. |

The settings in use are the defaults with `/config/system.ini` laid over them.
A key in `/config` replaces the default; a new key or section is added.
`transom config show` prints the result, with each value's file and line.

**Quirks and limits**

- **A mistake ignores the whole file.** If `/config/system.ini` has any error
  (bad syntax, an unknown section or setting, a value of the wrong kind),
  Transom ignores all of it and starts on the built-in settings. The console
  and `transom-init.log` show the file, line and problem. This is deliberate,
  so a typo can never stop the PC from starting. Check a file with
  `transom config check` before restarting.
- **Unknown names are errors, not silently ignored.** `[sytem]` or
  `restrat = always` is reported, so a misspelling never just does nothing.
  The sections reserved for later roadmap steps (other `[roles.*]` and
  `[hardware]`) are accepted and shown, but nothing acts on them yet.
  `[roles.desktop]`, `[roles.web]`, `[roles.files]`, `[roles.freelancer]` and
  `[gameservers.NAME]` are described in `roles.md`, `[updates]` in `updates.md`, `[security]` in `security.md`, `[network]`,
  `[firewall]` and `[remote]` in `network.md`, `[power]` in `hardware.md`.
- **Names ignore case.** `[System]` and `[system]` are the same section.
  Service names are shown in lower case.
- **Some settings can't come from /config.** `/config` is on the data disk,
  so it doesn't exist until the `drives` startup item has mounted it.
  `[drives]`, and every startup item listed before `drives` (udevd and
  udev-coldplug by default), always use the built-in settings. Changing them
  in `/config/system.ini` has no effect.
- **Without a data disk**, `/config` is an empty folder in memory, and logs
  are kept in memory (`/var/log/transom`). Both are lost at shutdown.
- **With a data disk**, its `config` folder becomes `/config` (it is created
  if missing) and logs go to `/data/logs`.

## [system]

| Setting | Default | Meaning |
|---|---|---|
| `hostname` | `transom` | The computer's name: letters, digits and `-`, at most 63, not starting or ending with `-`. Stored in lower case. |
| `log_size` | `1M` | A log is rotated when it passes this size. Smallest: 4K. |
| `log_keep` | `4` | How many rotated copies to keep (`name.1.log` is the newest). 0 to 100. |
| `timezone` | `UTC` | The time zone, a name from `/usr/share/zoneinfo` (`Australia/Sydney`, `Europe/London`). `/etc/localtime` points to it from the next start; the desktop's clock and programs show local time. A name that isn't there gives UTC. |
| `region` | `auto` | How dates, times and numbers are written (R15, `desktop.md`, Region): `AU`, `NZ`, `GB` (or `UK`), `IE`, `US`, `CA`, `ZA`, `IN`, or `auto`, the time zone's country (Australia when it isn't one of these). Sessions and services get its locale (`LANG=en_GB.UTF-8` ...) from their next start. |
| `keyboard` | `us` | The keyboard layout (XKB: `us`, `gb`, `de`, `fr` ...), with a variant after a colon (`de:nodeadkeys`). Used by the desktop from its next start; a layout XKB doesn't know gives `us`. Text consoles keep the US layout. |

## [drives]

| Setting | Default | Meaning |
|---|---|---|
| `data` | `TRANSOM-DATA` | Filesystem label of the data disk, mounted at `/data` with `nosuid,nodev`. `none` = no data disk. Any filesystem the kernel reads works; NTFS uses the kernel's `ntfs3` driver. An ext4 data disk keeps 1% of its space for the system (the installer formats it so; one made with ext4's usual 5%, before 1.0, is changed once at start, `tune2fs -m 1`). |

The data disk is looked for once, at the `drives` startup item. Other
drives (USB sticks, other partitions, discs) are mounted as D:, E: ... by
the `volumes` service whenever they appear (see `desktop.md`, Drive
letters); their letters are kept in `/config/drives.ini`.

## The Settings app

**Settings** (start menu, or *All settings* in the desktop's quick
settings) shows every setting of this file, page by page: **System**
(above its settings, from R15: *Make a problem report*, the recovery key
and *Start over*, `accounts.md`),
Network, Firewall and remote access, Power, Games and performance, Server
roles, Updates, **Security** (R12, `security.md`: the security layers'
state above the `[security]` settings), Startup and **Services** (one service at a time, picked
from a list, with each of its settings); and **Accounts** (`accounts.md`): who can sign
in, with *Make administrator* / *Make standard*, *Remove*, and *Add an
account* (each change asks on the secure prompt; a new account's password
goes to authd directly, never on a command line); and **Personalise**:
your own colours, dark mode, taskbar, background (a picture or a
slideshow folder) and touchpad, kept in your own `desktop.ini`
(`desktop.md`) and changed at once, with no Apply and no password
(`transom-settings personalise` opens it); and **Printers**
(`hardware.md`, Printing): the printers found on the network and the ones
added, each with its state, the default, a test page, its queue, and
adding, removing, pausing and making it the default (each of those asks on
the secure prompt; `transom-settings printers` opens it). Each has a line of help and the control
its value needs (a switch, a list or a box to type in). Changes are marked
until applied; **Apply** saves them all to `/config/system.ini` with one
approval on the secure prompt, and transom-authd checks the result exactly
as Transom will read it, so a value Transom wouldn't take is refused with
the reason. **Reset** puts a changed setting back to the built-in value.

- **Adding**: Network has *Add an interface*, Server roles *Add a game
  server*, Services *Add a service*: type a name, then fill in its rows
  (they appear at the top of the page, or are picked on Services); nothing
  is written until Apply. An added section with nothing filled in is
  forgotten.
- **The essential services aren't offered**: the services and startup
  items Transom can't start without (udevd, udev-coldplug, drives,
  generate, firewall, dbus, authd, volumes, console) are changed only in
  this file, so Settings can't break the computer's start. Game servers'
  services (`gs-NAME`) are on Server roles instead.
- **Network interfaces** show their own settings once they have a
  `[network.NAME]` section (added here or with *Add an interface*).
- **Removing** a service, game server or interface isn't in Settings:
  delete its section in this file (`transom admin config ...`).
- **Most changes take effect at the next start**, as with `transom admin
  config set`; Settings says so when it saves. Without a data disk the
  settings last only until the computer is switched off.
- **Personal settings** (light or dark, accent colour, screens, Jalousie's
  memory limit) are in each person's own files and the desktop's quick
  settings, not here.

## [roles.desktop]

| Setting | Default | Meaning |
|---|---|---|
| `enabled` | `yes` | Start the graphical desktop. `no` leaves every console with text sign-in (a server). |
| `console` | `tty1` | The console the desktop runs on. tty2 (Ctrl+Alt+F2) has a text sign-in. |

With user accounts, the desktop's console shows the graphical sign-in
screen; on the live disc (no accounts) it starts the desktop straight away.
A computer with no graphics device (no `/dev/dri/card*`) keeps text
sign-in on that console too. See `desktop.md`. A server also switches off
the desktop's services in `[startup]`: the Server profile, `roles.md`.

## [startup]

One line per item, `name = yes` or `name = no`, started in file order:

```ini
[startup]
gpu-select = yes
udevd = yes
udev-coldplug = yes
drives = yes
gpu-driver = yes
generate = yes
firewall = yes
dbus = yes
authd = yes
volumes = yes
power = yes
bluetooth = yes
seatd = yes
network = yes
wifi = yes
time = yes
discovery = yes
printing = yes
usb-printers = yes
sshd = no
console = yes
```

(`guard` and `security-lists`, R12, in `security.md`: the ransomware
tripwire and File history, and the list service, which downloads only
when `[security] lists` says so, ten minutes after start-up at the
earliest. The network items are described in `network.md`; `seatd` in `graphics.md`;
`volumes` in `desktop.md`; `power`, `bluetooth`, `discovery`, `printing`,
`usb-printers`, `gpu-select` and `gpu-driver` in `hardware.md`.)

- To leave an item out, set it to `no` in `/config/system.ini`. It keeps its
  place in the order.
- An item added in `/config/system.ini` starts after all the built-in items,
  in the order you list them.
- Every item except the built-in ones needs a `[services.<name>]` section.
- A daemon with `ready` set, and every oneshot, holds up the next item until
  it is ready or finished. If that takes longer than its `timeout`, startup
  carries on and says so on the console.

Built-in items:

| Item | What it does |
|---|---|
| `drives` | Mounts the data disk at `/data`, its `config` folder at `/config` and its `users` folder at `/users` (in memory without a data disk), moves the logs there, generates the account files (see `accounts.md`), then applies `/config/system.ini` (host name, groups, and the rest of the startup list). |

## [groups.NAME]

Every service runs in one of five resource groups (cgroups): `system`,
`servers`, `desktop`, `apps` and `game`. No other names are allowed.

| Setting | Meaning |
|---|---|
| `cpu_weight` | Share of the processor when it is busy, 1 to 10000 (100 is normal). Defaults: system 100, servers 50, desktop 200, apps 100, game 400. |
| `io_weight` | Share of disk time, 1 to 10000. Only works with a disk scheduler that supports it (BFQ); otherwise it is noted in `transom-init.log` and ignored. |
| `memory_high` | Above this, the group's memory is reclaimed hard (it slows down). |
| `memory_max` | The group can never use more than this; past it, the kernel ends a process in the group. |

## [gamemode]

Game Mode (design 7, roadmap step 10): while a game runs, everything else
steps aside. It is on while a bottled program marked as a game runs
(`game = yes` in its `app.ini`: `transom admin bottle set ID app game
yes`), or while `transom game-mode` runs, and only for programs in the
desktop of the person at the computer; it needs no password. It ends when
the last game ends, even one that crashed. transom-authd turns it on and
off, and its log (`transom log authd`) lists each action.

| Setting | Meaning |
|---|---|
| `game_weight` | The game's own cgroup's CPU weight (its bottle's, in the person's session): 10000 by default, where other programs have 100 |
| `system_weight`, `servers_weight` | The `system` and `servers` groups' CPU weights while it is on: 25 and 10 by default (background services and server roles are throttled, not stopped); their own weights come back after |
| `background_cores` | On a computer with at least six cores, `system` and `servers` are kept to its last this many cores (2 by default; 0: anywhere), leaving the rest to the game and the desktop |
| `power_mode` | `performance` (the default) has transom-powerd run flat out while it is on, over the chosen power mode, and on battery too; `keep` leaves the power mode alone |

Quirks and limits:

- **Steam and Heroic games** turn it on through transom-portal (the
  GameMode service they ask) when started with `gamemoderun` (Steam's
  launch options) or Heroic's Game Mode switch (docs/flatpak.md); other
  games need `game = yes` (bottles) or `transom game-mode` alongside.
- **Desktop effects, file indexing and update checks** (design 7) have
  nothing to turn off or pause yet: Transom has none of them.
- **The game's own cores**: the game and the desktop share the cores left
  to them; the game isn't pinned to cores of its own.

## [limited]

What limited accounts may do (R13, `accounts.md`, Limited accounts).
Settings shows these on its Security page.

| Setting | Default | Meaning |
|---|---|---|
| `installed_programs_only` | `yes` | Limited accounts run only programs installed for everyone (`accounts.md`) |
| `usb_storage` | `blocked` | `blocked`: removable drives (USB, SD cards, discs) only from `allowed_drives`, or allowed until unplugged by an administrator; `allowed`: any |
| `allowed_drives` | (none) | Drives limited accounts may always use, comma separated: `vvvv:pppp:serial` (one USB drive: maker, model, serial number, as `transom drives`' list in `/run/transom/drives.ini` names it, `drive_id`), `vvvv:pppp` (every drive of that model), or a disk's identity. An administrator adds one from its prompt (*Always allow this drive*) |

A change to `allowed_drives` or `usb_storage` takes effect at once
(transom-volumes looks again when authd saves the file); edited by hand,
at the next drive plugged in or removed.

## [accessibility]

The computer's own accessibility setting (R14, `accessibility.md`; each
person's own are in their `accessibility.ini`, set in Settings,
Accessibility). Settings shows it on its System page.

| Setting | Default | Meaning |
|---|---|---|
| `sign_in_screen_reader` | `no` | The screen reader (Orca) reads out the sign-in screen from the start (Windows+Ctrl+Enter starts it there anyway) |

## [vpn.NAME]

A VPN connection for everyone on the computer (R14, `network.md`, VPN),
with its secret file in `/config/vpn`: `type` (`wireguard`, `openvpn`,
`ikev2`, `openconnect`), `server`, `user`, `protocol` and `remote_id`.
`transom admin vpn add` writes both; managed mode can set them.

## [graphics]

The NVIDIA driver from the non-free firmware pack (`hardware.md`, *The
NVIDIA driver*). Read at each start, by the `gpu-driver` startup item.

| Setting | Meaning |
|---|---|
| `nvidia` | `auto` (the default): NVIDIA's driver for the NVIDIA cards it supports (GeForce GTX 750 and newer), nouveau for the rest. `off`: nouveau for every NVIDIA card. |

Quirks and limits:

- **On the live disc** the setting can't be kept between starts (no data
  disk); add `transom.nvidia=off` to the boot entry instead, or choose
  *basic graphics*.

## [services.NAME]

A name may use letters, digits, `-` and `_`.

| Setting | Default | Meaning |
|---|---|---|
| `description` | | Shown by `transom startup`. |
| `exec` | (required) | The command, starting with a full path. A oneshot may have several lines, run in turn. |
| `type` | `daemon` | `daemon` keeps running and is supervised. `oneshot` runs to the end. |
| `restart` | `always` (daemon) | `always`, `on-failure` (only after a non-zero exit or a crash) or `never`. Oneshots never restart. |
| `ready` | | A path that the daemon creates once it is ready, such as its socket. Startup waits for it. |
| `timeout` | `90s` | How long startup waits for `ready`, or for a oneshot to finish. |
| `user` | `root` | Account to run as, from `/etc/passwd`. |
| `group` | `system` | Resource group (see above). |
| `tty` | | Runs on a terminal instead of logging: a name such as `tty2` or `ttyS0`, or `console` for one copy on every active console (the screen's `tty0` becomes `tty1`), and on `tty2` too where `tty1` is one. |
| `log` | `yes` | Write the service's output to `/data/logs/<name>.log`. |
| `env` | | Extra environment variables: `NAME=value, NAME2=value`. |
| `stop_timeout` | `10s` | How long a stopping service gets before it is killed. |
| `cpu_weight` | | As for groups, within the service's group. |
| `memory_max` | | Memory limit for the service and everything it starts. |
| `tasks_max` | | Most processes and threads the service may have at once. |
| `capabilities` | | Rights of root a service that isn't root keeps: only `net_bind_service` (ports below 1024, for the Web role). |
| `seccomp` | `none` | `strict`: system calls no service needs (mounting, loading kernels or modules, BPF, tracing other processes, io_uring, swap, reboot, raw I/O) are refused with "operation not permitted" (`hardening.md`). |
| `part_of` | | Another service this one belongs to: it starts, stops and restarts with that one, and has no startup item of its own (File sharing's discovery responder, which runs as another account, is part of `files`). |
| `input` | `no` | `yes`: the service takes console input from a pipe (`/run/transom/input/<name>`, root only) instead of nothing; an administrator sends it a line with `transom admin service send NAME TEXT`. |
| `readable`, `writable` | | With either set, the service is sandboxed (Landlock, with no new privileges): it may read and run only below the `readable` paths, and change only below the `writable` ones; anything else, even files readable by everyone, it can't open. A path may name a setting: `${roles.web.folder}`. A path that doesn't exist is skipped. A service that may read `/etc` may also read the files its links lead to elsewhere (the DNS servers file `/run/transom/resolv.conf`, the hosts file, the time zone, the machine id): the sandbox checks the file a link leads to, not the link. |
| `needs` | | A path the service waits for: it starts once that exists (`/sys/class/bluetooth/*`: once that folder has anything in it). Until then `transom startup` shows it as `no-device`. A service that ends by itself once the path is gone (the last USB printer unplugged) waits for it again. |

**How services are run**

- **The command is not a shell line.** Spaces separate words. `'...'` and
  `"..."` quote, and a backslash escapes the next character. Pipes,
  redirections and `$VARIABLES` need a shell: `exec = /usr/bin/bash -c '...'`.
- **The environment starts empty**, then gets `PATH=/usr/bin`,
  `LANG=en_AU.UTF-8`, `HOME`, `USER`, `LOGNAME` and `SHELL` from the account,
  `TERM=linux`, and the `env` setting.
- **A service that isn't root gets no supplementary groups** yet: only its
  account's main group. Accounts arrive in step 4.
- **Each service runs in its own cgroup**,
  `/sys/fs/cgroup/<group>/<service>`. A copy on a terminal is named after it,
  for example `console@ttyS0`. Everything it starts stays in that cgroup, so
  it is stopped with the service and `transom ps` can tell where it came from.
- **A person's session** (2026-11-18) has its own cgroup inside its
  console's: `console@tty1/session-NAME`, given to the person (cgroup v2
  delegation). The session's own processes (its shell, the desktop) are in
  `session-NAME/main`; each program the desktop starts is in
  `session-NAME/app-PROGRAM` (instances of one program share it), each
  bottle in `session-NAME/bottle-ID`. transom-login itself waits in
  `console@tty1/login`. So the session can give its programs limits of
  their own (Jalousie's memory limit); `transom ps` and Task Manager name
  them ("transom-notepad in the session of robin on tty1").
- **When a daemon's main process ends**, anything it left running is killed.
  Then it is restarted by its policy: after 0.1 seconds if it had run for at
  least 10 seconds, otherwise after 1 second, doubling up to 30 seconds while
  it keeps failing quickly.
- **A oneshot with several commands** stops at the first one that fails.
- **Stopping** sends HUP (to services on a terminal), then TERM to every
  process in the service's cgroup, and kills whatever is left after
  `stop_timeout`.
- **A service with `needs`** is started when its startup item is reached
  if the path is there; otherwise it waits, and a device rule
  (`transom service devices-changed`, run by udev) starts it once the
  path appears. It is not stopped if the device goes away again.
- **`log = no`** discards the output. Services on a terminal don't log; their
  output goes to the terminal.

## Logs

- One file per service in `/data/logs` (in memory without a data disk),
  plus `transom-init.log` for Transom's own start-up and shutdown messages.
- Each line starts with the date and time in **UTC**, whatever
  `[system] timezone` says, so logs read the same after the zone (or
  summer time) changes.
- Output is written line by line. A line longer than 16 KiB is split.
- Rotation: `name.log` → `name.1.log` → `name.2.log` …, keeping `log_keep`
  copies.

## The transom command

`transom help` lists every command. Looking needs no authorisation; changing
asks for a password through transom-authd (see `accounts.md`).

| Command | What it does |
|---|---|
| `transom config show [section]` | The settings in use, each with its file and line |
| `transom config check [file]` | Checks `/config/system.ini` (or another file) |
| `transom startup` | Startup items in order: on/off, state, where set, description |
| `transom ps` | Every process with its origin, and a count of unknown ones |
| `transom service list` / `status NAME` | Services started since boot: state, process, restarts, since, last event, where set |
| `transom service start/stop/restart NAME` | Changes a service now (asks for authorisation) |
| `transom service try-restart NAME` | Restarts it only if it is running (used by device rules) |
| `transom network`, `transom firewall` | Interfaces, addresses, DNS and time servers; open ports and why |
| `transom log NAME [LINES]` | The end of a log (40 lines by default) |
| `transom accounts`, `transom whoami` | The accounts, and who you are |
| `transom game-mode` / `game-mode status` | Game Mode until Ctrl+C (at the computer, in the desktop), or what it is on for (see [gamemode]) |
| `transom admin ...`, `transom password` | Changes that need authorisation; see `accounts.md` |
| `transom poweroff` / `reboot` | Switches off or restarts (also as `poweroff`, `reboot`) |
| `transom firmware` | The non-free firmware pack and the drivers that use it (see `hardware.md`) |
| `transom power`, `sleep`, `hibernate`, `power-mode`, `brightness` | Battery and power; changes need no password at the computer itself (see `hardware.md`) |
| `transom-bottle ...`, `transom admin bottle ...` | Windows programs: installing, running, their `app.ini` (see `bottles.md`) |

**Quirks and limits**

- **`start` and `stop` last until the next restart.** To change what starts
  with Transom, use `[startup]` in `/config/system.ini`.
- **`stop` and `restart` wait** for the service to end (up to its
  `stop_timeout`) before replying.
- **Origins in `transom ps`:** `transom-init` (process 1), `kernel thread`,
  `transom-init helper` (short programs Transom runs itself, such as `blkid`
  when looking for the data disk), `kernel helper` (a program the kernel
  starts itself, such as `modprobe` loading a driver it needs; it usually
  ends within a second), `service NAME (file:line)`, `session of
  NAME on TTY` (a signed-in user), `administrator shell for NAME`, or
  `unknown`. An unknown process was started outside Transom's control. That
  should never happen, and the automated tests check for it.

## Signals to process 1

| Signal | Effect |
|---|---|
| `SIGINT` (Ctrl-Alt-Del), `SIGTERM` | restart |
| `SIGUSR2`, `SIGPWR` | switch off |

At shutdown every service is told to stop at the same time, with no
ordering. Transom waits up to the longest `stop_timeout` (at most 30
seconds). Then it ends anything left, unmounts `/config` and `/data`, and
switches off or restarts.
