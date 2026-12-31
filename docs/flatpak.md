# Flatpak: Linux apps

Linux apps come through **Flatpak** (design 5.2; roadmap step 10): Steam,
Heroic, Chrome, Zen, Firefox, VLC and so on, from **Flathub**. Each runs in
Flatpak's sandbox (bubblewrap): it sees its own files and only what it
asked for when it was published, not your whole home folder. Windows
programs go in bottles instead (`bottles.md`).

## Installing

**The Software app** (start menu: Software) is the easy way: *Get apps*
searches the lists of the repositories Transom knows (*Refresh the list*
fetches them; it needs the internet) and installs an app for everyone;
*Installed* lists Flatpak apps and Windows programs with *Remove*;
*Updates* lists Flatpak apps with a newer version and updates one or all.
Each change for everyone asks on the secure prompt. *Install a Windows
program…* opens a setup file the same way double-clicking it in File
Explorer does (`bottles.md`).

**Flathub comes set up** for everyone: Transom ships its repository file
(`/usr/share/flatpak/remotes.d/flathub.flatpakrepo`, with Flathub's signing
key), and Flatpak adds it the first time apps are installed for everyone.
Every download from it is checked against that key.

| To | Command |
|---|---|
| install an app for everyone | `transom admin flatpak install flathub org.videolan.VLC` |
| remove it | `transom admin flatpak remove org.videolan.VLC` |
| add another repository for everyone | `transom admin flatpak remote-add NAME https://.../NAME.flatpakrepo` |
| install an app for yourself only | `flatpak --user remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo`, then `flatpak --user install flathub org.videolan.VLC` |
| run an app | its start-menu entry, or `flatpak run org.videolan.VLC` |
| update everything you installed for yourself | `flatpak --user update` |
| fetch the repositories' lists of apps (for searching) | `transom admin flatpak refresh` |
| update the apps installed for everyone | `transom admin flatpak update [APP]` |

Installing for everyone changes the system, so it goes through
transom-authd and asks for an administrator (the live account confirms),
as installing a Windows program for everyone does; authd's log lists it.
Installing for yourself needs nothing. Installed apps show in the start
menu (Flatpak's own folders are among the places it reads), each in a
cgroup of its own named by its ID (`transom ps`: "org.videolan.VLC in the
session of robin").

## Where apps are kept

| Installed | Folder |
|---|---|
| for everyone | `/var/lib/flatpak`, kept on the data disk (`/data/flatpak`); without one (the live disc), in memory until shutdown |
| for yourself | `~/.local/share/flatpak` |
| each app's own files | `~/.var/app/ID` |

## Other drives (a Steam library on D:)

A Flatpak app sees your home folder, not Transom's other drives
(`/volumes/D` and so on), unless it asks for them: Steam's *Add drive*
offers nothing on D: (the maintainer, 2026-11-24). Let an app see a drive, once,
in Terminal (no password: it's your own setting for the app), then restart
the app:

    flatpak override --user --filesystem=/volumes/D com.valvesoftware.Steam

Steam's Settings > Storage > Add drive then shows D: (or choose another
location and pick `/volumes/D`). `flatpak override --user --show APP` lists
what was given; `--nofilesystem=/volumes/D` takes it back. From the seventh
update, Software's Installed page has a **Drives** box on each Flatpak
app: ticked, the app can open all your drives (`/volumes`) from its next
start. **File pickers** in Flatpak apps (Open,
Save, a folder for Steam's library) hand the chosen file or folder to the
app through the desktop portal's document store, a FUSE file system at
`/run/user/UID/doc`; from the sixth update Transom mounts it through
transom-authd for the person's own folder (Transom's `fusermount3`; there
is no setuid one), and before that pickers couldn't give an app anything
outside its own folders. Choosing a folder (Steam's *Let me choose another
location*) works from the seventh update; before it Transom's portal
refused folder pickers, and Steam answered "not a valid Steam location"
(the maintainer, 2026-11-24: a library can be added by hand meanwhile, with
Steam closed, as a second entry in
`~/.var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/libraryfolders.vdf`
and `config/libraryfolders.vdf`). An ext4 drive suits Steam's Linux games and
Proton best; Proton games on an NTFS drive can fail.

## Desktop portals

Flatpak apps reach the desktop through **xdg-desktop-portal**, answered on
Transom by its own backend, **transom-portal** (both started by D-Bus when
first asked):

| Portal | What it does on Transom |
|---|---|
| File chooser | Transom's own Open and Save as dialog (File Explorer's) |
| Settings | light or dark, and the accent colour, from the desktop's settings |
| Game Mode | a game asking for it (through the portal from a Flatpak app, or directly with `gamemoderun`) turns on Transom's Game Mode (`system-ini.md`, [gamemode]) while it runs |
| Open a link or file | the portal's own: the app set for it (Jalousie for web pages) |
| Screen sharing (ScreenCast) | from R12: the compositor's picker (naming the app from its desktop file), then a PipeWire stream of what was chosen, on a connection that sees only that stream (`screen-sharing.md`) |
| Screenshot, pick a colour | from R12: the snip view with the app's name, every time (an app asking for a "non-interactive" screenshot gets it too); the picture saved in Pictures\Screenshots and handed to the app through the document store |
| Camera (the question) | from R12: transom-portal's access question (a window with the portal's Allow and Deny). The answer is kept for the app by the portal; `flatpak permission-reset APP` forgets it (the window says so) |

transom-portal also answers games that ask the usual GameMode service
directly (`com.feralinteractive.GameMode`: Steam's and Heroic's
`gamemoderun`, games built with libgamemode), so they need no Feral
gamemoded.

## How it is built

- **Flatpak 1.18** with **ostree** as its store, downloading through
  **libcurl** (HTTPS by OpenSSL) and checking signatures with **GnuPG**
  through gpgme. Its sandbox is **bubblewrap**, with no setuid helper:
  Transom's kernel lets programs make user namespaces, as bottles do; and
  **xdg-dbus-proxy** filters what apps say on D-Bus.
- **No system helper or polkit** (design 3.3): installing for everyone is
  `flatpak --system` run by transom-authd as root.
- Only what Flatpak needs of each library (`recipes/*/recipe.ini` lists the
  differences from Arch): GnuPG checks signatures only (no smart cards, key
  servers or S/MIME); curl has no HTTP/2 or HTTP/3; image loading
  (gdk-pixbuf, for checking app icons) reads PNG only; AppStream is the
  library alone.

Tests: `flatpak` (a tiny runtime and app built in the VM, installed for
oneself and for everyone) and `flatpak-share` (R12: an app built in the VM
from Transom's own programs shares the screen, takes a screenshot and asks
for the camera through the portals).

## Quirks and limits

- **Only some portals**: file chooser, settings, Game Mode, screen
  sharing, screenshots, the camera's question (R12), and those the portal
  answers itself (opening links and files, notifications ...). One file
  or one folder at a time (Transom's dialog doesn't take several);
  printing through the portal, accounts, location and background apps
  have no backend yet, and apps asking for them are told no.
- **No video objects on PipeWire's own socket** (R12): an app given
  PipeWire's socket in its manifest (OBS's has
  `--filesystem=xdg-run/pipewire-0`) sees sound devices and streams on it,
  read and call only, as WirePlumber gives Flatpak apps; Transom also
  hides every video object from it (webcams, other apps' screen shares;
  `recipes/wireplumber/50-transom-flatpak.conf`), which it could
  otherwise record. Screen shares and cameras come through the portals'
  own connections instead. Apps without that line in their manifest
  (most) get no PipeWire socket at all. Test: `flatpak-share`.
- **A change of light or dark** reaches Flatpak apps the next time they
  start.
- **The file chooser isn't covered by a test yet** (the `portals` test
  checks the settings and Game Mode): the VM image has no tool to send it
  a request.
- **Software installs for everyone only**: an app just for yourself is
  still installed with the `flatpak --user` commands above (Software lists
  and removes it).
- **Software searches only fetched lists**: on a new installation, or
  offline, *Refresh the list* first; a repository whose list couldn't be
  fetched is left out of the search, not reported.
- **No app pictures or icons in Software yet**: names and one-line
  descriptions only.
- **The secure prompt names `transom`** as the program asking when
  Software installs or removes something for everyone: Software asks
  through the `transom` command.
- **Apps installed for everyone aren't updated by themselves**: Software's
  *Updates* page (or `transom admin flatpak update`) updates them when you
  ask.
- **Steam games turn Game Mode on only with `gamemoderun %command%`** in a
  game's launch options (Steam's own setting; Heroic has a Game Mode
  switch per game), as on other Linux systems.
- **Steam and Heroic** themselves are on the real-hardware list (step 15):
  they need the internet and an account, which the VM tests don't have.
- **Installing needs 500 MB free** on the disk it goes to (ostree's own
  margin, `min-free-space-size`): with less, Flatpak says "Not enough disk
  space" even for a small app.
- **A repository without signatures** can be added only as `--unsigned`,
  and authd's prompt says so; it is meant for a local repository of your
  own.
