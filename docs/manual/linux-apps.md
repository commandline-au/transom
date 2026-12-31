# Linux apps and the Software app

Transom runs Linux apps as well as Windows programs. Many apps you may know have a
Linux version: Firefox, Chrome, VLC, LibreOffice, Thunderbird, OBS, Steam. Where
there is one, it's often the better choice, since it fits in with the desktop.

They come from Flathub, a large public store, through the **Software** app in the
start menu. Transom checks each download is really from there.

## Get an app

1. Open **Software**. The first time, press **Refresh the list**, which needs the
   internet.
2. On **Get apps**, type the app's name, or what it does, and press **Enter**.
3. Press **Install**. An administrator approves it.

The app is then in the start menu for everyone who uses the computer.

**Install a Windows program…** on the **Installed** page opens an installer you've
downloaded: see [Windows programs](windows-programs.md).

## Update and remove apps

**Apps don't update themselves.** Open the **Updates** page now and then, and press
**Update all**. Transom's own updates are separate: see [Updates](updates.md).

**Update all** updates the apps that are only yours too.

**Installed** lists your Linux apps and Windows programs, with **Remove** beside
each. An app's own settings and files stay in your folder, in case you install it
again.

## What an app may see

Each app runs in a space of its own. It sees its own files, and whatever it was
published with access to. When you open or save a file in one, it's given the file
you choose.

**Your other drives.** An app can't see `D:` and the rest unless you allow it. On
Software's **Installed** page, tick **Drives** beside the app, then start the app
again. Steam needs this before it can keep games on another drive: see
[Games](games.md).

**The screen.** An app that wants to share or record your screen has to ask each
time: see [The desktop](desktop.md).

**The camera.** Many apps ask once, with **Allow** and **Deny**, and your answer is
kept. To be asked again, use the app's ID, which **Installed** shows beside its
version:

```
flatpak permission-reset com.example.App
```

## Install an app for yourself only

Software installs for everyone. To install one for your own account, with no
administrator, type these in Terminal. The first line is needed once:

```
flatpak --user remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak --user install flathub org.videolan.VLC
```

Software then lists it as **Just you**, and can update and remove it.

## Commands

| Command | What it does |
|---|---|
| `flatpak run APP` | starts an app by its ID |
| `transom admin flatpak install flathub APP` | installs one for everyone |
| `transom admin flatpak remove APP` | removes it |
| `transom admin flatpak update` | updates every app installed for everyone |
| `flatpak --user update` | updates those installed for you alone |
| `transom admin flatpak refresh` | fetches the list of apps |
| `transom admin flatpak remote-add NAME ADDRESS` | adds another store for everyone |
| `flatpak override --user --filesystem=/volumes/D APP` | lets an app see drive D: alone |
| `flatpak override --user --show APP` | shows what you've allowed it |

An app's own files are in `.var/app/APP` in your folder. Press **Show hidden** in
File Explorer to see it.

## Limits

- **Software shows names and short descriptions only**, with no pictures, icons or
  ratings.
- **The search uses the last list you fetched.** If an app is missing, press
  **Refresh the list**. A store whose list couldn't be fetched is left out without a
  message.
- **Installing needs 500 MB free**, even for a small app.
- **On the Transom USB stick**, apps you install are gone when you switch off.
- **The approval question names *transom* as the program asking**, not Software.
- **A change of light or dark** shows in an app the next time you start it.
- **An Open window in an app takes one file or folder at a time.**
- **Some apps can't print, find your location, or keep running in the
  background**: they ask for it, and are told no.
- **A store that isn't signed** can be added only with `--unsigned`, and the
  question says so. Do it only for a store of your own.
