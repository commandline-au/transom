# Server roles

A role is a job this computer does for other devices on your network: sharing
files, streaming films, running a game server. Every role is off until you turn
it on.

Each role has an account of its own, and the firewall opens only its ports, only
while it's on. `transom firewall` lists them. When you play a game in Game Mode,
roles step back so the game runs well.

## Turn a role on

An administrator does this:

1. Open **Settings**, **Server roles**, and turn the role on. Press **Apply**.
2. Restart. It then starts with the computer every time.

To start it now instead of restarting, use Terminal. For file sharing, whose
name there is `files`:

```
transom service restart firewall
transom service start files
```

| Role | Its name in Terminal | Where to find it |
|---|---|---|
| **File sharing** | `files` | `\\NAME` in File Explorer on Windows |
| **Web role** | `web` | `http://NAME` in a browser |
| **Media server** | `media` | `http://NAME:8096` |
| **StepHub** | `stephub` | `http://NAME:8642` |
| **Freelancer server** | `freelancer` | in the game's list of servers |
| A game server | `gs-` and its name | in the game |

`NAME` is this computer's name, from **Settings**, **System**. If a device can't
find it, use the address that `transom network` shows.

`transom log files` shows what a role has been doing. Use its own name in place
of `files`.

**Except for the web, every role answers your home network only.** For people
elsewhere, connect them to your home network with a VPN.

## Share files

Turn on **File sharing**. Two kinds of folder are then shared:

- **The Public folder**, `C:\Users\Public`. Anyone on your home network can read
  what's in it, without a password. They can't change it. Anyone with an account
  on this computer can put files there.
- **Your own folder**, if you choose to. Only you can open it, and you can
  change files there too.

To share your own folder, run this in Terminal and choose a *sharing password*:

```
transom sharing on
```

On Windows, open `\\NAME` with your account's name and the sharing password.
**Use a different password from your usual one**: the way Windows shares files
means it has to be kept less safely. `AppData`, `Settings` and hidden files
aren't shared.

On a Mac, use Finder's **Connect to Server** and type `smb://NAME.local`.

`transom sharing` shows what's shared, and `transom sharing off` stops sharing
your folder. To stop sharing the Public folder, turn off **Share the Public
folder** in Settings.

## Stream films, music and photos

The media server is **Jellyfin**, which has apps for TVs, phones and tablets.
It's a download of about 150 MB from jellyfin.org, and needs 2.5 GB free.

1. In Terminal, run `transom admin media install`.
2. Turn on **Media server**, as above.
3. On any device at home, open `http://NAME:8096` in a browser, and follow
   Jellyfin's own setup.

Keep shared films and music in the Public folder. Jellyfin can't read people's
own folders, because they're private.

To install it without the internet, put Jellyfin's two files in a folder and add
that folder's path to the command in step 1. The versions must be the ones
Transom expects: if they aren't, it names the file.

After a Transom update that brings a newer Jellyfin, run the command again.

## Host a web site

Turn on **Web role**, and put your files in `C:\Users\Public\Website`. The first
page is `index.html`.

| Setting | What it does |
|---|---|
| **Web site folder** | where the files are |
| **Web site port** | `80` unless you change it |
| **Web site domain** | a name that points to this computer, if you have one |
| **Web pages (Quill Server Pages)** | runs pages with code in them: see [Web pages with Quill](web-pages.md) |

**This role answers anyone who can reach the computer**, not only your home
network. Usually your router stops everyone outside.

**With a domain**, the site has HTTPS, with a certificate from Let's Encrypt
that renews itself. For that, your router must send ports 80 and 443 to this
computer.

## Run a game server

Any game that offers a dedicated server for 64-bit Linux can run as a role.

1. Copy the server's files to this computer.
2. In Terminal, give it a name and say where the files are:

```
transom admin gameserver install valheim /users/sam/valheim-server
```

Then, in **Settings**, **Server roles**, type the same name and press **Add a
game server**. Fill in its rows and press **Apply**:

| Row | What to put |
|---|---|
| **Command** | how to start it, such as `./valheim_server.x86_64 -name Home -port 2456` |
| **Ports** | what players connect to, such as `udp/2456-2458` (1024 and up) |
| **Start with the computer** | **Yes** to start it every time |
| **Memory limit** | the most it may use, such as `4G`, or nothing |
| **Folder** | nothing, unless the files are somewhere else |
| **Description** | a line for you |

`transom gameservers` lists them. To type a command on a server's own console,
and see its answer:

```
transom admin service send gs-valheim save
transom log gs-valheim
```

## Freelancer server

This runs the dedicated server of the Freelancer remake, for players at home.
The server is made on the Windows PC that builds the remake, with
`build-linux-server.cmd`. Copy the `freelancer-server` folder it makes to this
computer, then:

```
transom admin freelancer install /users/sam/freelancer-server
```

Turn on **Freelancer server** in Settings. There you can also set its name,
description, port, the most players, and whether players can fight each other.

To give a player the administrator's rights:

```
transom admin service send freelancer admin Juni
```

`deadmin`, `ban`, `unban` and `stop` work the same way. After `stop`, it stays
off until you start it or restart the computer. Installing a newer build keeps
the players' characters. Restart the role afterwards.

## StepHub

StepHub is a server for a business: programs in the Step language, shared data,
scheduled jobs and dashboards, which people use in their browsers. It's a
separate product, with its own licence.

1. Unpack its Linux package on this computer.
2. In Terminal, run
   `transom admin stephub install /users/sam/stephub-1.0.0-linux-x64`, with your
   own folder's path.
3. Turn on **StepHub**, and open `http://NAME:8642`. The first visit makes
   StepHub's first administrator.

**StepHub HTTPS** in Settings adds a secure address, on port 8643. Browsers warn
about it until you tell them to trust StepHub's certificate. StepHub's own
guide, at `http://NAME:8642/docs`, explains how.

**Back up `/data/roles/stephub/data`**: everything people store is there.
Installing a newer version keeps it. Restart the role afterwards.

## A computer with no screen

If you choose **Server** when you install Transom, it starts without a desktop,
and uses less memory. You sign in with text, at the computer or over SSH: see
[Network](network.md).

To turn a desktop computer into one later, put this in
[system.ini](settings-file.md) and restart:

```ini
[roles.desktop]
enabled = no

[startup]
seatd = no
bluetooth = no
printing = no
discovery = no
```

Leave out the lines for anything the server still needs, such as printing.

Choosing **Both** gives you the desktop, with roles to turn on when you want
them.

## Limits

**All roles**

- **Changes to a role's settings** take effect at the next start, or after
  `transom service restart firewall` and then `transom service restart` with the
  role's name.
- **A VPN into your home network counts as the home network.**
- **Media, Freelancer, StepHub and game servers need a disk**: they can't be
  installed while Transom runs from the USB stick.

**File sharing**

- **Only the Public folder and people's own folders** can be shared.
- **Windows 7 and 8 don't list this computer.** Type its address instead, such
  as `\\192.168.1.20`. Windows 10 and later, and Macs by name, find it.
- **Devices that know only SMB 1 can't connect**: Windows XP, some old media
  players, and some printers' scan-to-folder.
- **Printers aren't shared.**
- **The live session's folder can't be shared.**

**Media**

- **Films are converted by the processor**, not the graphics card. An older
  computer may manage only one at a time.
- **Its port can't be changed** from 8096.
- **Titles in other alphabets** may not sort as you'd expect.

**Web**

- **Anyone with an account here can change the site**, because it's in the
  Public folder. Choose another folder to prevent that.
- **No PHP**, and no passing requests on to other programs.
- **A link in the site to a file outside its folder** isn't served.

**Game servers**

- **No servers made only for Windows**, and no 32-bit ones. SteamCMD is 32-bit,
  so download a server's files on another computer.
- **A server can write only in its own folder.**
- **Game servers can read each other's folders.**

**Freelancer**

- **Players with mods that change the game are refused.**
- **Other settings**, such as level limits, can't be changed.

**StepHub**

- **It needs about 1.3 GB**, and more as its data grows.
- **PROC PYTHON needs a processor from about 2009 or later.** In a virtual
  machine, give it the host's processor type.
- **Folders you share through it** must be ones its account, `stephub`, can
  open, such as one on another drive.
- **It isn't held in by Transom's sandbox**, as the other roles are. It keeps
  people apart itself.
- **Text sorts in plain character order**, not by a language's rules.
