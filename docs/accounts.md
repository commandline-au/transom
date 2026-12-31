# Accounts, sign-in and authorisation

How Transom knows who you are, and how system changes are approved (roadmap
step 4; design 3.3 and 3.5).

## Accounts

| Kind | What it can do |
|---|---|
| **Administrator** | Approves system changes with their own password. |
| **Standard** | Uses the computer. A system change needs an administrator to type their name and password at the prompt. |
| **Limited** (R13) | Uses only installed programs, only at the desktop (below, Limited accounts). A system change needs an administrator, as for a standard account. |
| **Live** (`live`) | Exists only while there is no user account at all, as on the live disc. An administrator with no password: prompts only need a confirmation. |
| **System** (`root`, `nobody`, and one per service: `dbus`, `dhcpcd`, `chrony`) | Built in. Can't sign in. |

### Where they are kept

| File | Contents | Who can read it |
|---|---|---|
| `/usr/lib/transom/defaults/accounts.ini` | Built-in accounts and groups, and what every user account gets (`[users]`) | everyone |
| `/config/accounts.ini` | User accounts: `[accounts.NAME]` with `full_name`, `role` (administrator, standard or limited) and `uid` | everyone |
| `/config/passwords.ini` | One section per account: its yescrypt `hash`, the day it was `changed`, and its wrapped `vault` key (the sign-in keyring, below) | root only |

`/etc/passwd`, `/etc/group` and `/etc/shadow` are links to files generated
from these into `/run/transom/etc`, at every start and after every change.
Standard programs (`id`, `ls -l`, OpenSSH) read them as usual. Editing
`/etc/passwd` directly isn't possible, because it is regenerated.

Use `transom admin account ...` rather than editing the files by hand.
Transom checks every change before saving it.

### Quirks and limits

- **A mistake in `/config/accounts.ini` stops all sign-ins.** That includes
  the live account: a typo must never open a passwordless administrator.
  The console says which file and line is wrong. Until a recovery boot exists
  (roadmap step 13), fix the file by attaching the data disk to another
  computer.
- **An account with no password** in `passwords.ini` can't sign in until an
  administrator sets one (`transom admin account password NAME`).
- **Names:** a lower-case letter first, then `a-z`, `0-9`, `-` or `_`, up to
  32 characters. Built-in names (`root`, `live`, group names such as
  `audio`) can't be used.
- **User IDs** start at 1000. On the live disc the `live` account holds
  1000, so the first account added there gets 1001.
- **Each user also gets a private group** with the same name and number, and
  is a member of `users`, `render` (the GPU), `uucp` (serial ports),
  `network` (Wi-Fi with `iwctl`) and `seat` (the desktop's access to
  screens and input devices, through seatd). The list is `[users] groups`
  in the built-in file. Sound cards, webcams, game controllers and optical
  drives are not group-owned: they belong to whoever is signed in at the
  computer, while they are (see `hardware.md`, Device access). Until step
  8 users were also in `audio`, `video`, `input` and `optical`; `input` let
  any program read the keyboard directly.
- **Home folders** are `/users/NAME`, made at first sign-in, readable only
  by their owner. With a data disk, `/users` is its `users` folder, so homes
  are kept. Without one, they are in memory and lost at shutdown.
- **Removing an account keeps its home folder.** Delete it from an
  administrator shell if you want it gone.
- **The last administrator can't be removed or made standard or limited**,
  and nobody can remove the account they are using.
- **A new role applies from the account's next sign-in.** A session
  already running keeps what it started with; the message says so when
  the account is signed in.
- **New passwords need at least 8 characters.** A longer passphrase is better
  than a short complicated one.
- **Changing a password** (R16): Settings > Accounts, **Change password**
  on your own row (the current password, then the new one twice), or
  `transom password` in a terminal. Your saved browser passwords stay
  readable (the sign-in keyring is wrapped again with the new password)
  and the recovery key still works (it is the computer's, not the
  password's). On anyone else's row, **Set a new password** is for a
  forgotten one: an administrator approves it on the secure prompt (as
  `transom admin account password NAME`), and that person's saved browser
  passwords can't be read afterwards. A domain account's password is the
  domain's (Settings says so; see Domain accounts below). Until R16 only
  the terminal could change one (found by the maintainer, 2026-12-16).
- **Text consoles aren't limited** to one session; the "one interactive
  session" rule (design 3.5) is for the desktop and remote desktop.

## Limited accounts

A limited account is for someone who should use the computer but not
change what runs on it: a child's account, a shop's counter PC, an
office's staff accounts (R13, roadmap; with Active Directory later, AD
groups will choose who is limited). It is set by an administrator
(`transom admin account role NAME limited`, or Settings, Accounts).

What a limited account gets, so far:

- **Only the desktop.** It signs in at the computer's sign-in screen or by
  remote desktop. A text console refuses it after checking its password
  ("This account can sign in only to the desktop."), and so does SSH
  (`DenyGroups limited` in sshd's settings), even with a key: either would
  give it a shell, which is what Terminal gives. authd's log and sshd's
  log record the refusals.
- **The group `limited`** (95) lists every limited account; SSH and the
  session's restrictions look for it.
- At a prompt it is as a standard account: an administrator types their
  name and password.
- **Removable drives only once an administrator allows them** (below).
- **Installed programs only** (below).

### Installed programs only

With `[limited] installed_programs_only = yes` (the default), a limited
account runs only what is installed: Transom's own programs (the verified
system image), Windows programs installed for everyone (`bottles.md`) and
Flatpak apps installed for everyone. In layers:

- **The desktop**: Terminal isn't in the start menu or any right-click
  menu, and doesn't open for it (a notification says so); Windows+R and
  the start menu's search open installed apps (by name), files and
  folders, never a command. Double-clicking a Windows program that isn't
  installed says *This program isn't installed, and your account runs
  only installed programs*. Scripts (`.bat`, `.cmd`, `.ps1`, `.sh`,
  `.py`, `.js`, `.vbs`) open as text, as they do for everyone. Its own
  start-menu entries (`~/.local/share/applications`) and Flatpak apps
  installed for itself are ignored.
- **An administrator may install a program at its prompt**, as on
  Windows: File Explorer's *Install…* and the Software app ask for an
  administrator's name and password, and what they install is then
  installed for everyone.
- **The kernel**: its session's own view (above) has its folder, `/tmp`,
  `/var/tmp`, shared memory (`/dev/shm`), its runtime folder and every
  drive mounted `noexec`, so no program or library there runs or loads,
  whatever starts it (a download, an email, a copy, an installed
  program).
- **Wine**: Transom's Wine refuses a Windows program or DLL on a `noexec`
  file system (`recipes/wine/noexec-images.patch`; Wine otherwise reads
  such a file into memory and runs it), so an installed program can't
  start one from the person's Documents or a USB stick either. An
  installed program's own files, including those it updated in the
  person's layer, run as usual.
- **No trial mode**: a Windows program in trial mode (`security.md`) isn't
  run for a limited account until an administrator trusts it.
- **The log**: what the desktop and transom-bottle refuse is in authd's
  log (`transom log authd`: *limited account NAME: refused: ...*).

**Quirks and limits**

- **Programs that run scripts themselves still can**: an interpreter
  that is installed (Python, Quill, a game's mod loader, a Windows
  program's macros) runs a script it is given, as on Windows without
  script rules. Quill and Step under application control are a later R13
  step (roadmap).
- **Game launchers can't run games for a limited account**: Steam,
  Heroic and the like keep games in the person's folder or on a drive,
  where nothing runs. Install the games' launcher for everyone and let
  the games be played from an administrator's or standard account, or
  turn `installed_programs_only` off.
- **A refusal by the kernel or Wine isn't logged**, only those the
  desktop and transom-bottle make; the program that tried sees *Permission
  denied* (`EACCES`), or for a Windows program the error Windows gives
  for a program blocked by policy.
- **What an installed program writes into its own folder** (its bottle,
  through the person's layer) can run, as it does on Windows for a
  program installed per user: the administrator chose to trust that
  program.

### Removable drives for limited accounts

With `[limited] usb_storage = blocked` (the default), a limited account
can't open a USB stick, USB disk, SD card or disc unless an administrator
allowed it. Internal disks aren't affected (they are approved for
everyone, `desktop.md`, Drive letters), and nor are administrators and
standard accounts, who use any drive as before.

- **File Explorer shows a blocked drive** as *USB drive (E:), needs an
  administrator*, nothing of what is on it. Double-clicking it offers
  **Allow until it's unplugged** (a teacher letting a student copy a
  file) and **Always allow this drive**; either asks for an
  administrator on the secure prompt. From a console:
  `transom admin drive allow E` (until unplugged) or
  `transom admin drive allow E --always`.
- **Always** puts the drive on the allow-list, `[limited] allowed_drives`
  in system.ini (Settings, Security: *Limited accounts: allowed drives*):
  a USB drive by its maker, model and serial number
  (`0781:5583:4c530001231120115142`), or every drive of a model by the
  first two (`0781:5583`, e.g. a company's encrypted sticks); a drive
  that isn't USB (an SD card in a built-in reader) by its disk's
  identity. Taking an entry off (in Settings) blocks the drive again at
  once.
- **How it is enforced**: a limited session has its own view of the
  drives (a mount namespace of its own, made as it starts): the system's
  mounts reach it, except under `/volumes`, where transom-volumes puts
  only the drives it may use, and takes them out again when they are
  blocked, ejected or gone. Its programs, bottles and Flatpak apps see
  the same. The drive itself stays mounted for everyone else, so this
  covers every file system (FAT, NTFS, Linux ones, discs) whatever the
  permissions stored on it. `transom log volumes` records each change
  (*limited session N: E: put in*).
- **Optical drives**: a limited account doesn't get the device access the
  person at the computer normally gets (`hardware.md`, Device access), so
  it can't read a disc's raw device (audio CDs, disc burning); a data
  disc is a drive like any other.
- **Phones** (R14, `desktop.md`, Phones): a phone's storage is a removable
  drive, blocked for limited accounts like a USB stick unless allowed (by
  its maker, model and serial number); USB tethering is a network
  connection and works.
- `[limited] usb_storage = allowed` lets limited accounts use any drive.

**Quirks and limits**

- **A limited account on a computer with no desktop** (a server install,
  or no graphics card) can't sign in at all: there is only the text
  console.

## Guest and kiosk

Two ways to share a computer (R13), both in system.ini (Settings, System):

**The Guest account** (`[guest] enabled = yes`): the sign-in screen offers
**Guest**, which signs in without a password, at the computer only (not a
text console, SSH or remote desktop). It is a limited account (installed
programs only, removable drives only once allowed: above), and its folder
(`/users/guest`) is emptied when it signs out, and again before its next
sign-in, so nobody finds the last person's files. Its user number is 59999;
an account can't be called `guest`. Its lock screen opens without a
password (there is none).

**A kiosk** (`[kiosk]`): the computer starts straight into one program,
signed in as an account of its own, full screen, with no taskbar, start
menu or desktop keys (Windows key, Alt+Tab, Windows+R ...); if the program
is closed it starts again.

| Setting | Meaning |
|---|---|
| `enabled` | `yes` to start the kiosk instead of the sign-in screen |
| `account` | The local account it signs in as (make it limited; an administrator is refused) |
| `app` | The program: an installed app's ID (its desktop file's name, as the start menu knows it: `transom-notepad`, a Flatpak's `org.videolan.VLC`, a Windows program's) |
| `url` | Or a web page, shown in Jalousie (`https://...`); with `app`, given to the app |

**Ctrl+Alt+Del** asks for an administrator's name and password on the
secure prompt; given, the kiosk closes and the sign-in screen shows, until
the computer restarts (`transom kiosk exit` from a console does the
same). authd's log records the kiosk's sign-ins and the leaving.

**Quirks and limits**

- The kiosk's program is full screen, but a program that opens a second
  window (a dialog) shows it full screen too.
- A kiosk is for one screen: other screens show the wallpaper only.
- Test: `kiosk`, `guest-mail`.

## Domain accounts

A Transom computer can join an Active Directory domain (R13), so the
people of an organisation sign in with their domain accounts, as on a
Windows PC in the domain.

**Joining** needs the domain's DNS name, a domain administrator's name and
password, and this computer's DNS server to be the domain's (as DHCP
usually gives on an organisation's network; otherwise `[network] dns`):

```
transom admin domain join corp.example.com --user Administrator
Domain password for Administrator: ********
Authorisation needed: join this computer to the domain corp.example.com (as Administrator)
Password for robin: ********
This computer is in the domain corp.example.com (CORP). ...
```

It asks a domain controller for the domain's NetBIOS name, writes
`[domain]` (`name`, `workgroup`) to system.ini, makes the computer's
account in the domain (Samba's `net ads join`, the password given on a
pipe, never in its arguments) and starts domain sign-in (the `winbind`
service, at every start from then on). `transom domain` shows the
domain, the roles and whether a domain controller answers.
`transom admin domain leave --user Administrator` takes the computer out
again (a domain administrator removes its account); domain users' folders
are kept.

**Who may sign in, and as what**: any domain user, as on Windows. Their
role here comes from their AD groups (`[domain]` in system.ini, Settings,
Accounts):

| Setting | Default | Domain users in these groups are |
|---|---|---|
| `administrators` | `Domain Admins` | administrators: they approve changes with their own domain password |
| `standard` | (none) | standard accounts |
| (anyone else) | | limited accounts (installed programs only, removable drives only once allowed: Limited accounts, above) |

Group names are as AD has them (`Staff`, `CORP\Staff` and `staff` are
the same). A person's groups are read at each sign-in, so a change in AD
applies from their next one.

**Signing in**: the sign-in screen has an **Other user** tile when the
computer is in a domain: type the domain user's name (`alice`, or
`CORP\alice`) and password. A text console takes the name the same way
(limited accounts, as always, only at the desktop); so does remote
desktop. Their folder is `C:\Users\NAME` (`/users/NAME`), made at their
first sign-in.

- **Their user numbers come from the domain** (from 100000: the domain's
  RID added), the same on every Transom computer in it, so their files on
  a shared disk stay theirs.
- **A Kerberos ticket** is made at sign-in (`/tmp/krb5cc_UID`, kept fresh
  by winbind while they are signed in), for the domain's network shares.
- **Offline sign-in** (`[domain] offline_sign_in = yes`, the default): a
  person who has signed in here before can sign in with their last good
  password while no domain controller answers (a laptop away from the
  office); authd's log says *offline*. Away from the office (another
  network's DNS answers that the domain isn't there) it is quick; when the
  domain's own DNS servers are there but don't answer, winbind waits for
  them first, and the sign-in can take a minute or more.
- The local device groups (screens, GPU, Wi-Fi) are given at sign-in, as
  local accounts have them.

**Quirks and limits**

- **A local account of the same name wins**: a domain user named like a
  local account can't sign in here (rename one of them).
- **Passwords are the domain's**: `transom password` refuses a domain
  account (change it on a Windows computer of the organisation, or ask
  IT); an expired domain password can't be changed at Transom's sign-in
  screen yet, which says so.
- **SSH is for local accounts only** on a computer in a domain (domain
  users have no password Transom's SSH server can check, and limited
  domain users must not have a shell).
- **Domain users aren't listed** on the sign-in screen or in Settings'
  Accounts page (as on Windows, they type their name).
- **No Group Policy**: Transom doesn't read Windows' GPOs; managed mode
  (below) is Transom's own signed settings in SYSVOL.
- **Entra ID (Azure AD) isn't supported**, only on-premises Active
  Directory (and Samba domains).

### Managed mode

An organisation manages its Transom computers through the domain itself,
with Transom's own settings (Transom doesn't read Windows' Group Policy):
the same `system.ini` settings, signed with the organisation's key and
published in the domain's SYSVOL. A computer that joins pins the key, and
from then on applies those settings and won't let them be changed on it.

**For IT**, once, on any Transom computer:

```
transom managed keygen org.key               org.key (secret: keep it safe) and org.key.pub
transom managed sign settings.ini --key org.key    settings.ini.sig
```

Put three files in SYSVOL, in a `transom` folder
(`\\corp.example.com\SYSVOL\corp.example.com\transom\`): `key.pub`
(org.key.pub), `settings.ini` and `settings.ini.sig`. `settings.ini` is
written as `system.ini` is (`system-ini.md`), with any of its sections,
and `[managed]`:

| Setting | Default | Meaning |
|---|---|---|
| `refresh` | `1h` | How often computers fetch the settings (at least 5m) |
| `inventory` | (none) | A share (`\\server\inventory`, or with a folder) where each computer writes its hardware report (`transom hardware-report`) once a day, as `HOSTNAME.txt`; domain computers must be allowed to write there |

For example, the roles for AD groups, the USB allow-list for limited
accounts and the organisation's update mirror:

```ini
[domain]
administrators = Domain Admins, IT
standard = Staff
[limited]
allowed_drives = 0951:1666
[updates]
url = https://intranet.example.com/transom/update
[managed]
inventory = \\fileserver\inventory$
```

After each change to `settings.ini`, sign it again and replace both
files: computers refuse settings whose signature doesn't match the pinned
key, and keep the last good ones.

**On a computer**: joining the domain (above) pins `key.pub` if it is in
SYSVOL (*Managed by the domain: its settings key ... is pinned*), into
`/config/managed/keys`; if it isn't there yet, `transom admin managed pin`
pins it later. The `managed` service then fetches the settings at start
and every `refresh`, with the computer's own domain account, checks the
signature and keeps them as `/config/managed.ini`, laid over
`/config/system.ini`: what they set wins.

- **Managed settings are locked**: authd refuses a change to one (*set by
  your organisation (managed mode)*), and Settings says so on its row.
  Leaving the domain, which needs a domain administrator, ends managed
  mode (the organisation's settings and key are removed).
- `transom managed` shows the key, the last fetch and what is locked;
  `transom admin managed sync` fetches now.
- Most settings take effect at the next start, as when changed locally;
  the drive rules for limited accounts (`[limited]`) at once.
- **The update mirror** is `[updates] url` set here: a copy of Transom's
  update folders the organisation keeps (on HTTPS, or a share the
  computers open); updates are still signed by Transom's key, which the
  mirror can't change.
- A root shell (`transom admin shell`, an administrator's password) can
  still change anything, as a local administrator on Windows can: managed
  mode is for honest computers, not against their administrators.
- Test: `domain-managed`.

## Sign-in

Every console shows what the system is (kernel, verified image, data disk,
host name), then asks for a name and password. transom-login has
**transom-authd** check them, so every attempt, right or wrong, is in
authd's log. After a wrong password the next try waits 2 seconds. After 5
wrong passwords for one account within a minute, that account is refused
for the rest of the minute.

On the live disc (no user accounts) the console signs `live` in straight
away.

Signing in also makes the user's runtime folder, `/run/user/UID` (in
memory, readable only by them; `XDG_RUNTIME_DIR`), where the Wayland socket
and similar live.

Signing in starts your shell in a session of its own (`transom ps` shows
"session of NAME on ttyS0"). Signing out (`exit`) ends **every** program
started in that session, including ones left running in the background.

## Authorisation

Every system change goes through **transom-authd** (`/usr/bin/transom-authd`,
the `authd` service). There is no `sudo`, no `su`, and no setuid program in
the system image. The automated tests check all three.

```
you: transom service restart udevd
     Authorisation needed: restart the service udevd
     Password for robin: ********          (an administrator: their own password)

kid: transom service restart udevd
     Authorisation needed: restart the service udevd
     This needs an administrator.
     Administrator: robin
     Password for robin: ********
```

| Who asks | Prompt |
|---|---|
| an administrator | their own password, every time; there is no grace period |
| a standard account | an administrator's name and password |
| the live account | "Press Enter to approve" |
| root (an administrator shell) | none; the request is still logged |
| anyone switching off or restarting **at the computer** (a console) | none, as on Windows; remote sessions (SSH, step 5) need authorisation |

What can be asked for (all with the `transom` command):

| Command | Change |
|---|---|
| `transom service start/stop/restart/try-restart NAME` | a service, now (until the next start) |
| `transom admin config set SECTION KEY VALUE` | one setting in `/config/system.ini` |
| `transom admin config unset SECTION KEY` | back to the built-in value |
| `transom admin account add NAME [--admin\|--limited] [--name "Full Name"]` | a new account (asks for its password twice); standard unless `--admin` or `--limited` |
| `transom admin account remove NAME` | removes an account and ends everything it still runs (signed in over SSH or remote desktop); its home folder is kept |
| `transom admin account role NAME administrator\|standard\|limited` | changes its role |
| `transom admin account password NAME` | sets someone else's password |
| `transom admin shell` | a root shell, for repairs |
| `transom-bottle install FILE\|FOLDER` | a Windows program, installed for every account (`bottles.md`) |
| `transom-bottle remove NAME` (also `transom admin bottle remove NAME`) | uninstalls it for every account |
| `transom admin bottle set NAME SECTION KEY VALUE` | one setting in a Windows program's `app.ini` |
| `transom poweroff`, `transom reboot` (also `poweroff`, `reboot`) | switch off or restart |
| `transom password` | your own password; needs your current one, not an administrator |
| Settings, Accounts | the same as the `transom admin account` commands, in a window: add (with a password and an account type), remove, choose administrator, standard or limited |
| `transom sharing on` / `off` | share your own folder with the File sharing role, with a separate sharing password (`roles.md`); needs your current password |

### The log

transom-authd writes every request and sign-in to `/data/logs/authd.log`
(`transom log authd`):

```
sign-in kid on ttyS0: refused: wrong password
request 1 from kid (console@ttyS0, at the computer): restart the service udevd
request 1: refused: kid is not an administrator
request 1: refused: wrong password for robin
request 1: approved by robin
request 1: done: udevd starting (process 138)
```

Passwords never appear in it.

### Quirks and limits

- **On a text console, the prompt is shown by the `transom` command itself**,
  as `sudo` does. Another program running as the same user could imitate
  it. The secure prompt (the dimmed screen that no other program can draw
  on, design 3.3) comes with the desktop in roadmap step 7.
- **Three tries per request.** After a wrong password the next try waits 2
  seconds. After 5 wrong passwords within a minute, that person's requests
  are refused for the rest of the minute.
- **`transom admin config set` takes one-line values only.** It changes the
  line where the setting already is, so comments and order are kept, and it
  refuses a change that would leave the file invalid. Most settings take
  effect at the next start.
- **Without a data disk**, settings and accounts changed in a live session
  are kept in memory only, and the reply says so.
- **Adding the first account in a live session** ends the live account for
  the next sign-in. The live session already running carries on until you
  sign out.
- **The administrator shell** runs as root with its home folder `/root` in
  memory, so it is emptied at shutdown. It is opened and closed in authd's
  log, and `transom ps` shows it as "administrator shell for NAME".
  **Closing it ends every program started from it**, including ones left
  running in the background. Keys typed after `exit`, before
  "administrator shell closed" appears, can be lost.
- **Logs are readable by everyone**, `authd.log` included: who asked for what,
  but never a password. This follows design rule 2 (nothing hidden).
- **Reading the service list** (`transom service list`, `status`,
  `startup`) needs no authorisation. transom-init's control socket answers
  anyone for those, and takes changes only from root, which in practice
  means from authd.

## A forgotten password, and starting over (R15)

What the only administrator does when their password is forgotten (the
maintainer's decision, 2026-12-14): both of these work.

**The recovery key.** Installing Transom makes a **recovery key**, 48
digits in eight groups of six (as BitLocker's), shown on the installer's
last screen with *Save to a file…*: write it down or save it to a USB
drive, and keep it apart from the computer. Only its hash is kept
(`/config/recovery.ini`, root's alone). At the sign-in screen, **Forgot
password?** (under the password box) asks for an account's name, the
recovery key and a new password twice: authd checks the key and gives
the account that password, as an administrator setting it would (its
saved passwords in the browser can't be read any more). The key works for
any local account and stays valid; **Settings, System, *Make a new
recovery key*** (an administrator, on the secure prompt; or `transom
admin recovery-key`) makes a new one and the old one stops working, which
is also how a computer installed before R15 gets one. Wrong keys count
towards one limit for every account (five a minute), and each attempt is
in authd's log.

**Reset a password on the Transom USB stick.** Without the key: start the
computer from the Transom USB stick (or disc), open **Install Transom**,
and on its first screen choose **Reset a password on this computer…**:
the account's name and a new password (and, if its files are encrypted,
their passphrase). It finds the installed Transom by its data partition
and sets the password there. As with Windows and most systems, anyone with
the stick and the computer can do this; an encrypted computer is safe from
it without its passphrase.

**Start over** removes everything and keeps Transom (no reinstall): every
account and everyone's files, the programs and games installed, Wi-Fi
networks and settings. Copy off what you want to keep first; files are
deleted, not securely erased.

- **Settings, System, *Start over…*** asks twice (what goes, then the new
  first account: its name and password), then an administrator on the
  secure prompt; the computer restarts and removes everything before
  anything uses the data disk, and the new account signs in. The
  computer's name, time zone, keyboard and profile are kept. From a
  terminal: `transom admin start-over NAME [--name "Full Name"]`.
- **The boot menu's *Transom: start over (remove everything)*** is for
  when nobody can sign in: the computer asks twice on the screen as it
  starts (*yes*, then *START OVER* in capitals), removes everything, and
  starts with no accounts, as the live session; add one in Settings,
  Accounts. It comes with an update's system (the slot's own boot menu
  entries), so a computer gets it at its first R15 update.

### A system made to be copied

A disk that others copy (an appliance, a machine for a class) must not bring
its administrator's password with it, or every copy has the same one. With no
password for its administrator in `passwords.ini` and a file
`/config/first-start`, Transom's text console asks for one before its sign-in:
"This system is new. Choose the password of its administrator". It can be given
once, at a console only, and the file then goes. Nobody can sign in until then,
by any way. Remove also what else a computer has for itself: `recovery.ini`,
`machine-id`, SSH's keys in `/config/ssh`. The graphical sign-in screen doesn't
ask yet: this is for servers.

An appliance can be claimed from its product's web page instead, as a
customer expects (`[setup]` in system.ini):

```ini
[setup]
by = web                        ; console (the default) or web
page = http://{address}:8642/   ; {address}: each of this computer's IPv4 addresses
product = StepHub               ; what the console calls the page
```

- With `page` set, the text console shows where the page is above its
  sign-in ("StepHub is at: http://192.168.1.20:8642/"), for each address.
  On VirtualBox's NAT network (10.0.2.x) it shows `localhost`, which is how
  the PC running it reaches the forwarded port.
- With `by = web`, a new copy's console shows the page and a **setup code**
  instead of asking for the password: eight letters and digits (no I, O, 0
  or 1), made by authd when it starts and kept only in its memory (a restart
  makes a new one; it is never written to a file or a log). The page asks
  for the code and the administrator's password, and hands both to authd
  through the appliance's management service, which runs as the built-in
  account `manage` (uid 96): authd takes `manage` requests from that account
  alone. Wrong codes count towards one limit, five a minute, as wrong
  passwords do. The first to give the right code chooses the password; the
  code is no use after that. So nobody else on the network can claim a new
  appliance first: they would need to see its console.
- Enter at that screen asks for the password at the console instead, as
  without `by = web` (if the network is what is wrong). Whoever is at the
  console controls the virtual machine anyway.
- The console shows the page again when an address changes, while it waits
  to be claimed and at the sign-in prompt (the network may come after it).
- A service account whose home is under `/run` (`manage`'s is
  `/run/manage`, for its socket) has it made for it when the service starts,
  its own: nothing else can write there.

Quirks and limits:

- The recovery key resets a password; it doesn't open an encrypted data
  disk (that needs its passphrase) or bring back saved passwords.
- A computer installed before R15 has no recovery key until one is made in
  Settings.
- Start over can't remove an encrypted computer's files without its
  passphrase (the data disk stays locked); then reinstall from the USB
  stick.

## The desktop (roadmap step 7)

- **Sign-in screen:** on the desktop's console, transom-login runs the
  compositor in sign-in mode as the `greeter` account (built in: it may use
  the screen, nothing else, and can't sign in itself). The name and
  password go back to transom-login, which asks authd as for text sign-in.
- **Lock screen:** Windows+L. Unlocking asks authd to check the user's own
  password (`check` in the protocol); wrong passwords count towards the
  same limit as sign-in. The live account unlocks with a click.
- **Secure prompt:** requests from programs inside a desktop session are
  asked by the compositor, not the program (see `desktop.md`). authd only
  accepts `/usr/bin/transom-compositor` from the verified system image as a
  prompt, and only for requests from inside that compositor's session.
- **Signing out** stops every process left in the session (its cgroup),
  for text and desktop sessions alike: transom-login now waits for the
  session as root instead of becoming the shell.
- **Ending another user's process** (Task Manager, `transom admin
  end-process PID`) needs authorisation; process 1 and kernel threads are
  refused. **Ejecting a drive** at the computer needs none, as on Windows.

## The sign-in keyring (Jalousie step J7)

Each user account has a **vault key**: 32 random bytes that Jalousie's
password vault is encrypted with (`browser.md`, J7). authd makes it at the
account's first sign-in and keeps it in `passwords.ini` as `vault =
1$<setting>$<ciphertext>$<check>`: wrapped with key material derived from
the Transom password (yescrypt, the scheme of the password's hash, with a
setting and salt of its own), and checked with HMAC-SHA-256, so a wrong
password or a changed byte is noticed.

- **Signing in opens it**: authd holds the key in memory from the sign-in
  while the person's desktop runs (counted by the desktop's registration
  for the secure prompt), and forgets it when the last of their desktops
  ends. A key opened by a sign-in whose desktop never starts (a text
  console) is forgotten after 3 minutes.
- **Changing your own password** wraps it again with the new one, in the
  same write as the new hash.
- **An administrator setting someone's password** (`transom admin account
  password NAME`: a forgotten password) removes the stored key and the one
  held in memory: the saved passwords can't be read by anyone any more
  (owner, 2026-11-18). A new key is made at the next sign-in. authd's log
  says so.
- **The live account** has no password: its key is made when its desktop
  starts and never stored.
- **Who gets the key** (protocol messages `vault-key`, `vault-unlock`,
  `vault-confirm`): only Jalousie's browser process, from the system
  image's `/usr/lib/jalousie/jalousie`, started as `jalousie` with its own
  arguments only, without `LD_PRELOAD`, `LD_AUDIT` or `LD_LIBRARY_PATH`, in
  its owner's desktop. Anything else is refused and logged.
- **`vault-unlock`** (authd was started again and holds no key) asks for
  the person's password on the secure prompt and opens the stored key with
  it. **`vault-confirm show|copy|export`** asks on the secure prompt before
  Jalousie shows, copies or exports a password; one answer covers showing
  and copying for 5 minutes, exporting always asks. Wrong passwords count
  towards the same limit as sign-in.

Quirks and limits:

- **A forgotten password loses the saved passwords**, by design: the
  recovery key (below) gives the account a new password, not its saved
  passwords.
- **The key is in authd's memory while you are signed in**, as Windows
  keeps its DPAPI keys: someone with administrator rights on the running
  computer could read it. With the computer off, the disk alone gives
  nothing.
- **A key made before a password reset can't be brought back** by setting
  the old password again: the reset removed it.

