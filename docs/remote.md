# Remote desktop

Transom's desktop can be used from another computer on the home network
with **Remote Desktop** (RDP), the way Windows offers it: one person at a
time, signed in with their own name and password. It suits a Transom
server with no screen (the Server profile) as well as a desktop PC used
from the sofa or another room.

## Switching it on

In **Settings**, *Startup*, switch on **remote-desktop** (or
`transom admin config set startup remote-desktop yes`), then restart or
`transom service start remote-desktop` (and `transom service restart
firewall` to open the port at once). Port 3389 opens for the home network
only (`transom firewall` lists it).

The first start makes the computer's own certificate
(`/config/remote-desktop/cert.pem`, its key next to it, readable only by
root); clients show its fingerprint the first time and ask whether to
trust it. **`transom remote-desktop`** shows whether it is on, the
certificate's fingerprints (SHA-1 is what Windows calls the thumbprint:
compare it before trusting) and whose session is running.

## Connecting

From Windows: **Remote Desktop Connection** (`mstsc`), the computer's name
or address, and your Transom account's name and password. From Linux or a
Mac: any RDP client (FreeRDP, Remmina, Microsoft's Windows App) with *TLS*
security.

- Without a name and password (Windows' client sends them only when they are
  saved), or with wrong ones, Transom's **sign-in screen** shows. It names
  nobody (a name is typed) and has no power buttons and no password reset:
  anyone on the home network can reach it. A saved wrong password, or someone
  else's session running, is said there.
- The password is checked by transom-authd, as at the computer, and logged
  the same way (`transom log authd`); accounts without a password (the live
  session) can't connect.
- Your **remote session** starts at the size the client asks for (from
  640x480 to 3840x2160) and runs until you sign out (start menu, Sign
  out). Closing the client's window leaves it running: connecting again
  brings you back to it, fitted to the size asked for then (maximised
  windows too).
- **Connecting again takes over**: the same person's connection still open
  elsewhere (a laptop that slept, another computer) ends.
- **One person at a time**: while someone's remote session runs, others wait
  at the sign-in screen until they sign out.
- The remote session is its own: separate from anyone signed in at the
  computer (even the same person), with its own programs, in
  `/run/user/UID/remote`.

## How it works

`transom-rdp serve` (the service remote-desktop) is the RDP server
(IronRDP). A connection that brings no password gets
`transom-login --remote-greeter`, which runs `transom-compositor --remote
--greeter` as the `greeter` account in `/run/user/89/remote` and passes the
name and password typed to authd; it ends 10 seconds after its connection
does. Up to 8 connections may be waiting to sign in, one of them at the
sign-in screen, for 5 minutes. Once the password is accepted it starts the session through
`transom-login --remote NAME WIDTHxHEIGHT`, which runs
`transom-compositor --remote` as that person: the whole desktop, drawn in
software (Pixman) into a picture in memory instead of on a screen. The
compositor announces each changed rectangle; the server sends those,
compressed with RemoteFX when the client offers it (Windows' client does
on a fast connection) or QOI (IronRDP's clients), plain bitmaps
otherwise, and turns the client's keys (PC scan codes) and pointer into
input for the compositor. Tests: `remote-headless`, `remote-desktop`.

## Quirks and limits

- **Only TLS, not Network Level Authentication (NLA)**: Transom keeps
  passwords as one-way hashes, and NLA needs to know the password itself.
  So the sign-in screen can be reached before any password is checked.
- **Windows' client says "the connection was lost, possibly due to network
  connectivity problems"** after you sign out or another connection takes
  over: IronRDP's server can't send the reason Windows would show instead.
- **Windows' client connects twice**: once to look at the certificate (and
  ask about it), once to stay. Only the second is logged.
- Tried with Windows 11's Remote Desktop Connection (10.0.26100), 2026-12-20:
  in windows of several sizes (an odd width too) and full screen at
  3440x1440, with and without a saved password.
- **RemoteFX is lossy**: colours come through slightly changed (a clean
  picture again once nothing moves isn't sent yet). A client without
  RemoteFX or QOI gets plain bitmaps, heavy over slow Wi-Fi.
- **Video and games are slow**: the picture is drawn in software, with no
  graphics card, and only changed areas are sent.
- **No sound, clipboard, drives or printers** through the connection yet.
- **No changing size** while connected: close the window and connect again
  at the new one.
- **No screenshots or screen sharing inside the session** (Print Screen,
  Windows+Shift+S, a program's share picker): nothing reads the picture
  back there.
- **Keyboard shortcuts**: the Windows key, Alt+Tab and the like reach the
  remote desktop only when the client sends them (Remote Desktop
  Connection's *Local Resources*, *Apply Windows key combinations: On the
  remote computer*); a few of Transom's own shortcuts (screens, rotation)
  do nothing there.
- **Not sandboxed**: the server starts sessions, which run whatever their
  person may run, as the sign-in at the computer does (`hardening.md`).
- **Home network only**, as the other roles; for outside access use a VPN
  into the home network.
