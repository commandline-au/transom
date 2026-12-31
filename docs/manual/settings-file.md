# The settings file (system.ini)

Every setting of the computer is in one text file. **Settings** changes it for
you, so you may never open it. It's useful to read, to copy to another computer,
and for the few settings that aren't in Settings.

Your own preferences, such as colours and text size, are in the `Settings`
folder in your own files instead.

## How it works

| File | What it is |
|---|---|
| `/usr/lib/transom/defaults/system.ini` | the built-in settings. They can't be changed, and updates replace them. |
| `/config/system.ini` | your changes. In File Explorer, it's `C:\Config\system.ini`. |

Your file holds only what differs. Anything not in it keeps its built-in value.

## Change a setting

Use **Settings** if you can: it checks what you type, and one approval covers
everything you changed. **Reset** puts a setting back.

In Terminal:

```
transom admin config set firewall ping yes
transom admin config unset firewall ping
```

The words are the section, the setting and the value. Put a value with spaces in
quotes. To change several at once, with one approval:

```
transom admin config change set startup web yes set roles.web port 8080
```

**Most changes take effect at the next start.** Power, updates and the rules for
limited accounts' drives don't need one.

To write the whole file yourself, make a copy, check it, and put it back from an
administrator shell:

```
transom config check ~/Documents/system.ini
transom admin shell
cp /users/sam/Documents/system.ini /config/system.ini
```

**One mistake, and Transom ignores your whole file**, and starts on the built-in
settings. That way, a typing error can't stop the computer from starting. Always
run the check first: it names the line.

## See what's in use

| Command | What it shows |
|---|---|
| `transom config show` | every setting, with the file and line it comes from |
| `transom config show power` | one section |
| `transom config check` | whether your file has mistakes |

## The INI format

```ini
; A comment has a line to itself.
[section]
name = value

[services.example]
exec =
    /usr/bin/first
    /usr/bin/second
```

- Section and setting names ignore capitals, and use letters, digits, `_`, `-`
  and `.`.
- A comment starts with `;` or `#`, on a line of its own. After a value, those
  characters are part of the value.
- Indented lines continue the value above them.
- A setting or section that appears twice is a mistake. So is a name Transom
  doesn't know.
- The file is UTF-8. Windows and Linux line endings both work.

| Kind of value | How to write it |
|---|---|
| yes or no | `yes`, `no`, `true`, `false`, `on`, `off`, `1`, `0` |
| A size | a number with `K`, `M`, `G` or `T`, such as `512M` |
| A length of time | a number with `ms`, `s`, `m`, `h` or `d`, such as `90s`. A number alone is seconds. |
| A list | commas between the items |

In the tables below, the value in brackets is the built-in one.

## The computer

### [system]

| Setting | Meaning |
|---|---|
| `hostname` | the computer's name (`transom`). Letters, digits and `-`, up to 63. |
| `region` | how dates and numbers are written (`auto`, from the time zone): `AU`, `NZ`, `GB`, `IE`, `US`, `CA`, `ZA`, `IN` |
| `timezone` | a name such as `Australia/Sydney` (`UTC`) |
| `keyboard` | a layout, such as `us`, `gb`, `de` or `de:nodeadkeys` (`us`). Text screens always use the US layout. |
| `log_size` | a log starts afresh when it's this big (`1M`) |
| `log_keep` | how many old copies of each log to keep (`4`), up to 100 |

### [power]

| Setting | Meaning |
|---|---|
| `power_button` | `sleep`, `hibernate`, `shutdown` or `nothing` (`sleep`) |
| `lid` | closing the lid on battery: the same choices, or `lock` (`sleep`) |
| `lid_on_ac` | closing it while plugged in (`sleep`) |
| `lid_docked` | closing it with another screen connected (`nothing`) |
| `screen_off_after`, `screen_off_after_on_battery` | `30s` or more, or `never` (`10m`, `5m`) |
| `sleep_after`, `sleep_after_on_battery` | `30s` or more, or `never` (`30m`, `15m`) |
| `low_battery` | warns you (`10%`) |
| `critical_battery` | does what's next (`5%`). Must be lower than `low_battery`. Both go up to 50%. |
| `critical_action` | `hibernate`, `sleep` or `shutdown` (`hibernate`) |
| `profile`, `profile_on_battery` | `power-saver`, `balanced` or `performance` (`balanced`). A mode chosen in quick settings is used instead, until you change one of these. |

### [graphics]

| Setting | Meaning |
|---|---|
| `nvidia` | `auto` uses NVIDIA's driver where it suits the card. `off` uses the open one for every card. (`auto`) |

### [gamemode]

What happens while a game runs in Game Mode: see [Games](games.md).

| Setting | Meaning |
|---|---|
| `game_weight` | the game's share of a busy processor, 1 to 10000 (`10000`). Other programs have 100. |
| `system_weight`, `servers_weight` | the share for background services and for server roles (`25`, `10`) |
| `background_cores` | with six cores or more, keeps those two to this many (`2`). `0` lets them use any. |
| `power_mode` | `performance` runs flat out, even on battery. `keep` leaves the power mode alone. (`performance`) |

### [updates]

See [Updates](updates.md).

| Setting | Meaning |
|---|---|
| `url` | where updates come from: an `https://` address, or `file:///` and a folder. Empty: never looks. |
| `check` | `daily`, `weekly` or `never` (`daily`) |
| `install` | `auto`, or `notify` to be told only (`auto`) |
| `metered` | Wi-Fi networks not to download over |

## Network and sharing

### [network]

| Setting | Meaning |
|---|---|
| `dhcp` | gets addresses from the router, on every connection without a section of its own (`yes`) |
| `dns` | `auto`, or a list of name servers' addresses (`auto`) |
| `time_servers` | where the clock is set from (`pool.ntp.org`) |

### [network.NAME]

One connection, named as `transom network` shows it.

| Setting | Meaning |
|---|---|
| `address` | a fixed address and its length, such as `192.168.1.10/24` |
| `gateway` | the router's address |
| `dhcp` | `no` if there's an `address`, otherwise `yes` |

### [vpn.NAME]

`transom admin vpn add` writes this, and keeps the secret part elsewhere. The
name has up to 15 letters, digits, `-` and `_`.

| Setting | Meaning |
|---|---|
| `type` | `wireguard`, `openvpn`, `ikev2` or `openconnect` |
| `server` | for the last two, the server's name |
| `user` | the name to sign in with |
| `protocol` | for OpenConnect: `anyconnect`, `gp`, `fortinet`, `pulse`, `nc` or `array` (`anyconnect`) |
| `remote_id` | for IKEv2, the server's identity if it isn't its name |

### [firewall] and [remote]

| Setting | Meaning |
|---|---|
| `[firewall]` `allow` | ports to open, such as `tcp/8080, udp/27015-27030` (none) |
| `[firewall]` `ping` | answers when another computer pings this one (`no`) |
| `[remote]` `ssh_port` | the port for SSH (`22`) |
| `[remote]` `ssh_passwords` | allows SSH with a password, not only a key (`yes`) |

### [roles.NAME]

See [Server roles](servers.md). A role is turned on in `[startup]`.

| Setting | Meaning |
|---|---|
| `[roles.desktop]` `enabled` | starts the desktop (`yes`) |
| `[roles.desktop]` `console` | the text screen it takes (`tty1`) |
| `[roles.files]` `public` | shares the Public folder (`yes`) |
| `[roles.files]` `workgroup` | the Windows workgroup (`WORKGROUP`) |
| `[roles.web]` `folder` | the site's files (`/users/Public/Website`) |
| `[roles.web]` `domain` | the site's name on the internet (none) |
| `[roles.web]` `port` | used without a domain (`80`) |
| `[roles.web]` `pages` | runs `.qsp` pages (`no`) |
| `[roles.web]` `session_minutes` | 1 to 1440 (`20`) |
| `[roles.web]` `page_seconds` | 1 to 3600 (`30`) |
| `[roles.stephub]` `port`, `https_port` | 1024 and up (`8642`, `8643`) |
| `[roles.stephub]` `https` | serves HTTPS too (`no`) |
| `[roles.freelancer]` `name`, `description` | what players see (`Freelancer on Transom`, none) |
| `[roles.freelancer]` `port` | 1024 and up (`2302`) |
| `[roles.freelancer]` `pvp` | `optional`, `on` or `off` (`optional`) |
| `[roles.freelancer]` `max_players` | 1 to 1000 (`200`) |

### [gameservers.NAME]

| Setting | Meaning |
|---|---|
| `exec` | the command, run in the server's folder |
| `ports` | such as `udp/2456-2458`, 1024 and up |
| `folder` | where the files are (`/data/gameservers/NAME`) |
| `enabled` | starts with the computer (`no`) |
| `memory_max` | the most memory it may use (no limit) |
| `description` | a line for lists |

## People and security

### [security]

See [Staying safe](safety.md).

| Setting | Meaning |
|---|---|
| `check_programs` | checks Windows programs before they first run (`yes`) |
| `signed_programs` | `normal`, or `listed` for trusted publishers' only (`normal`) |
| `trusted_publishers` | names, or `sha256:` and a certificate's fingerprint |
| `trial_network` | lets programs in trial mode use the internet (`yes`) |
| `tripwire` | pauses a program that changes many files (`yes`) |
| `tripwire_files`, `tripwire_seconds` | how many files, within how long (`30`, `20s`). 5 files at least. |
| `backup_drive` | File history's drive. Choose it in Settings. |
| `backup_every` | how often to copy (`1h`) |
| `backup_hourly_for`, `backup_daily_for` | how long to keep every version, then one a day (`1d`, `30d`) |
| `backup_warn_after` | reminds you after this long without a copy (`7d`) |
| `lists` | downloads the lists of harmful programs and sites: `auto` (with the desktop), `yes` or `no` (`auto`) |
| `lists_every` | how often, `1h` or more (`12h`) |
| `abuse_ch_key` | your free key from abuse.ch |
| `browser_lists` | Jalousie warns about dangerous sites (`yes`) |

### [limited], [guest] and [kiosk]

See [Accounts and passwords](accounts.md).

| Setting | Meaning |
|---|---|
| `[limited]` `installed_programs_only` | limited accounts run only installed programs (`yes`) |
| `[limited]` `usb_storage` | `blocked` or `allowed` (`blocked`) |
| `[limited]` `allowed_drives` | drives they may always use |
| `[guest]` `enabled` | a guest account (`no`) |
| `[kiosk]` `enabled` | starts straight into one program (`no`) |
| `[kiosk]` `account` | the local account it uses, not an administrator |
| `[kiosk]` `app`, `url` | the program's ID, or a web address |

### [accessibility]

| Setting | Meaning |
|---|---|
| `sign_in_screen_reader` | reads out the sign-in screen from the start (`no`) |

### [scripts]

See [Web pages with Quill](web-pages.md).

| Setting | Meaning |
|---|---|
| `mode` | who may run only approved scripts: `open` (nobody), `limited` (limited accounts) or `locked` (everyone). (`open`) |
| `trusted_keys` | the public keys whose signatures count |
| `approved_folders` | folders whose scripts run unsigned, as full paths |

### [domain] and [managed]

See [For organisations](organisations.md).

| Setting | Meaning |
|---|---|
| `[domain]` `name`, `workgroup` | the domain. `transom admin domain join` writes these. |
| `[domain]` `administrators` | groups whose members are administrators (`Domain Admins`) |
| `[domain]` `standard` | groups whose members are standard accounts (none) |
| `[domain]` `offline_sign_in` | lets people sign in when the domain can't be reached (`yes`) |
| `[domain]` `home_drive` | the letter for a person's home folder, `D` to `Z` or `none` (`H`) |
| `[managed]` `refresh` | how often to fetch the organisation's settings, `5m` or more (`1h`) |
| `[managed]` `inventory` | a shared folder for hardware reports (none) |

## What starts with the computer

### [startup]

Each line is a service and `yes` or `no`. `transom startup` shows them in order,
with what each one does.

| Service | What it's for |
|---|---|
| `power` | sleep, battery, brightness |
| `bluetooth`, `wifi`, `network` | connections |
| `time` | setting the clock |
| `discovery` | finding printers, scanners and other computers |
| `printing` | printing |
| `guard` | pausing suspicious programs, and File history |
| `security-lists` | the lists of harmful programs and sites |
| `update-check` | looking for updates |
| `seatd` | giving the desktop its screen and keyboard. The desktop needs it. |
| `gpu-driver` | NVIDIA's driver |
| `sshd`, `remote-desktop` | signing in from elsewhere (`no`) |
| `files`, `web`, `media`, `freelancer`, `stephub` | server roles (`no`) |
| `winbind`, `managed` | domains. Joining one turns them on. |

**Leave these on**: `udevd`, `udev-coldplug`, `drives`, `generate`, `firewall`,
`dbus`, `authd`, `volumes` and `console`. The computer doesn't work properly
without them, so Settings doesn't offer them.

### [services.NAME]

A service of your own, or a change to one of Transom's. Add it to `[startup]`
too. It starts after the built-in ones.

```ini
[services.notes]
description = My notes server
exec = /data/notes/notes-server --port 8090
user = nobody
group = servers

[startup]
notes = yes
```

| Setting | Meaning |
|---|---|
| `exec` | the command, starting with a full path. It isn't a shell line: no pipes or `$VARIABLES`. Use quotes for spaces. |
| `description` | shown in lists |
| `type` | `daemon` keeps running. `oneshot` runs to its end, and may have several lines. (`daemon`) |
| `restart` | `always`, `on-failure` or `never` (`always`) |
| `ready` | a file the service makes when it's ready. The next one waits for it. |
| `timeout` | how long to wait for that (`90s`) |
| `stop_timeout` | how long it gets to stop before it's ended (`10s`) |
| `needs` | a path that must exist before it starts |
| `part_of` | another service that it starts and stops with |
| `user` | the account it runs as (`root`) |
| `group` | `system`, `servers`, `desktop`, `apps` or `game` (`system`) |
| `env` | variables, such as `NAME=value, OTHER=value` |
| `tty` | runs it on a text screen, such as `tty3`, instead of keeping a log |
| `log` | keeps its output (`yes`) |
| `input` | takes lines from `transom admin service send` (`no`) |
| `cpu_weight` | its share of a busy processor, 1 to 10000 (100) |
| `memory_max`, `tasks_max` | the most memory, and the most processes |
| `readable`, `writable` | with either, the only places it may read or change |
| `seccomp` | `strict` refuses system calls that no ordinary service needs (`none`) |
| `capabilities` | `net_bind_service` lets it use ports below 1024 without being `root` |

A service that stops is started again after a second, then at longer gaps of up
to 30 seconds if it keeps failing.

### [groups.NAME]

Five groups share the computer: `system`, `servers`, `desktop`, `apps` and
`game`.

| Setting | Meaning |
|---|---|
| `cpu_weight` | the share of a busy processor, 1 to 10000 (`100`, `50`, `200`, `100` and `400`, in that order) |
| `io_weight` | the share of a busy disk. Many computers ignore it. |
| `memory_high` | past this, the group is slowed down |
| `memory_max` | the group can't use more. Past it, a program in the group is ended. |

### [drives]

`data` is the label of the disk that holds everything (`TRANSOM-DATA`). It can
only be read, not changed: Transom needs it before it can read your file.

## The transom command

`transom help` lists everything. Looking needs no approval. Commands that begin
with `transom admin`, and the three that start, stop and restart services, ask
for an administrator.

| Command | What it does |
|---|---|
| `transom startup` | what starts with the computer, and where each is set |
| `transom service list` | the state of every service |
| `transom service status NAME` | one service |
| `transom service start NAME` | also `stop` and `restart`. Lasts until the next start. |
| `transom log NAME 100` | the last lines of a log. `transom-init` and `authd` are Transom's own. |
| `transom ps` | every running program, and what started it |
| `transom whoami` | your account and its type |
| `transom admin shell` | a Terminal that can change anything |
| `transom admin end-process PID` | ends any program |
| `transom poweroff`, `transom reboot` | switches off, or restarts |

Other chapters have the commands for what they describe.

Logs are in `/data/logs`, one file for each service. Their times are in
universal time (UTC), whatever your time zone.

## Limits

- **These can't be changed in your file**, because they start before it can be
  read: `[drives]`, and `gpu-select`, `udevd`, `udev-coldplug`, `usb-recover`
  and `drives` in `[startup]`.
- **Don't turn off `gpu-driver`** to avoid NVIDIA's driver: the screen may have
  no driver at all. Use `nvidia = off` in `[graphics]`.
- **Settings can't remove** a service, game server or connection. Delete its
  section from the file.
- **Anyone on the computer can read the file**, including a password you put in
  a game server's command.
- **On the USB stick, nothing is kept**: your file is in memory, and so are the
  logs.
- **If an organisation manages the computer**, its settings come first, and you
  can't change those.
- **A system service isn't given its account's extra groups**, only the main
  one.
- **Logs split lines longer than 16 KB.**
