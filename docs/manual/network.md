# Network

Plug in a cable and you're connected. For Wi-Fi, click the network icon at the
right of the taskbar.

With both, Transom uses the cable, and moves to Wi-Fi when you unplug it.

## Join a Wi-Fi network

1. Click the network icon (or press **Windows+A**), then the arrow on the
   **Wi-Fi** tile.
2. Click a network, type its password, and press **Connect**.

Transom joins it by itself from then on. Click it again to leave it. The cross
beside it forgets it, along with its password.

**A hidden network**: choose **Hidden network** at the end of the list, and type
its name.

**A work, school or university network** asks for a **User name** and
**Password**, and how it signs in: **PEAP** is the usual one. Fill in **Server
name to check** if your IT department gives you one. **Without it, Transom can't
tell the real network from a fake one with the same name**, which could collect
your password. If yours signs in another way (TTLS with MSCHAPv2), add it in
Settings.

**Settings**, **Wi-Fi** lists the networks saved for this computer. There you
can **Forget** one, turn off **Connect automatically**, or add one before you're
in range of it.

## Connect to a VPN

A VPN links you to another network through the internet, such as your office's.
An administrator sets it up once for everyone on the computer:

1. Open **Settings**, **VPN**, and go to **Set up a VPN**.
2. Type a short **Name**, and choose the **Kind**.
3. Choose the file or type the **Server** that your VPN provider or IT
   department gave you.
4. Press **Set up**, and approve it.

| Kind | What you need |
|---|---|
| **WireGuard** | a `.conf` file |
| **OpenVPN** | an `.ovpn` file. If it needs a name and password, you're asked for them when you connect. |
| **IKEv2** | the server's name, and perhaps its certificate. It's the kind built into Windows. |
| **OpenConnect** | the server's name and kind: Cisco AnyConnect, Palo Alto GlobalProtect, Fortinet, Pulse or Ivanti, Juniper, or Array |

To use it, click the **VPN** tile in quick settings (**Windows+A**) and press
**Connect**. Anyone signed in can.

In Terminal:

| Command | What it does |
|---|---|
| `transom vpn` | lists the VPNs, and which are connected |
| `transom vpn connect NAME` | connects one. `disconnect` ends it. |
| `transom admin vpn add NAME --type wireguard --file home.conf` | sets one up |
| `transom admin vpn add NAME --type openconnect --server vpn.example.com --protocol gp` | another example |
| `transom admin vpn remove NAME` | removes one |

## Open a shared folder on another computer

Type its path in File Explorer's address bar, such as `\\server\photos`. Type a
name and password if you're asked.

It opens as a drive of its own, starting from Z:, which only you can see.
Windows programs see it too. It goes when you sign out. To take it away sooner,
right-click it in **This PC** and choose **Disconnect**.

For a letter of your choice, in Terminal:

```
transom net use H: //server/photos --user alice
```

Use forward slashes here: Terminal reads a backslash as something else.

`transom net` lists yours, and `transom net use H: /delete` disconnects one.

To share this computer's folders with others, see [Server roles](servers.md).

## The firewall

Nothing from outside can connect to this computer unless you allow it. Anything
on this computer can connect out.

`transom firewall` in Terminal lists what's allowed in, and why. Things you turn
on open what they need: SSH, remote desktop and the server roles.

To open a port for something else, open **Settings**, **Firewall and remote
access**, and add it to **Open ports**, such as `tcp/8080` or `udp/27015-27030`.
It's open from the next start, or at once with:

```
transom service restart firewall
```

**One thing is open to begin with**: `udp/5353`, which finds printers, scanners
and other computers on your network. It's open on public Wi-Fi as well, as in
Windows when network discovery is on. It says only that your computer is there.
To close it, switch off **discovery** in **Settings**, **Startup**. Transom then
can't find network printers.

## Set an address yourself

Addresses come from your router. To give this computer a fixed one:

1. Find the connection's name with `transom network` in Terminal. It looks like
   `enp1s0` or `wlp2s0`.
2. In **Settings**, **Network**, type that name at the top and press **Add an
   interface**.
3. Turn off its **automatic address**. Fill in **fixed address** with its
   length, such as `192.168.1.10/24`, and **gateway**, your router's address.
4. Press **Apply**, and restart.

**Name servers (DNS)**, on the same page, is `auto`, which uses the ones your
router gives. List your own to use them instead, such as `1.1.1.1, 9.9.9.9`.

## Time

Transom sets the clock from the internet, using the servers at `pool.ntp.org`.
It checks shortly after the computer connects, and keeps the computer's own
clock right.

- **To use other time servers**, change **Time servers** in **Settings**,
  **Network**. Your router, or a server at work, may offer one.
- **To change the time zone**, use **Time zone** in **Settings**, **System**,
  and type a name such as `Australia/Sydney`. Both take effect at the next
  start.

There's no page for setting the clock by hand. On a computer that's never
online, do it in Terminal. Type `transom admin shell`, then:

```
date -s "2027-01-31 14:30"
hwclock --systohc
```

**If the clock is wrong at every start**, the small battery on the computer's
main board is probably flat. Transom corrects the time once it's online. Until
then, secure websites and updates may refuse to work.

**If you also start Windows on this computer**, its clock may be hours out at
first. Transom keeps the computer's clock in universal time, and Windows expects
local time. Windows puts itself right once it's online.

## Use this computer's Terminal from another one (SSH)

1. In **Settings**, **Firewall and remote access**, turn on **SSH**. Press
   **Apply**.
2. Restart. Or, to start it now, run these in Terminal:

```
transom service restart firewall
transom service start sshd
```

Then, from the other computer, `ssh NAME@COMPUTER`, with your account's name and
password.

To allow keys only, put yours in `.ssh/authorized_keys` in your own folder, and
turn off **SSH sign-in with a password**. Copying files with SFTP works too.

To run a command that needs approval straight from `ssh`, add `-t`, so it can
ask for your password:

```
ssh -t sam@mypc transom service restart printing
```

## Use this computer's desktop from another one

Remote desktop (RDP) lets one person at a time use this computer from another on
your home network.

1. In **Settings**, **Startup**, turn on **remote-desktop**. Press **Apply**.
2. Restart. Or run `transom service restart firewall`, then
   `transom service start remote-desktop`.

On the other computer, use **Remote Desktop Connection** on Windows, or an RDP
app such as Remmina or Microsoft's Windows App. Type this computer's name or
address, and connect. Transom asks for your user name and password. It doesn't
list who uses this computer.

To skip that, save them in Remote Desktop Connection: they're under **Show
Options**, with **Allow me to save credentials** ticked.

The first time, it asks whether to trust this computer's certificate. Compare
the fingerprint with what `transom remote-desktop` shows here: they should
match.

**It's a desktop of its own**, separate from any on this computer's screen, even
yours. Closing the window leaves it running, and you find it as it was next
time, fitted to the window you connect from. If you were still connected
somewhere else, that connection ends. Sign out from its start menu when you've
finished, so that someone else can connect.

Windows then says that the session has ended, and that it may be a network
problem. It isn't: you signed out.

## Limits

**Network**

- **Settings on the Network page** take effect at the next start.
- **Transom can't share its internet connection**, as a hotspot or through a
  cable.
- **If the router gives no address**, the connection has none. Windows would
  make one up, starting with 169.254.
- **Transom doesn't check whether another device already has its address.** If
  you set one by hand somewhere, keep it out of the router's range.
- **Names ending in `.local`** are looked up on your own network only. If your
  company's names end that way, switch off **discovery** in **Settings**,
  **Startup**.
- **An open port is open on every network.** You can't limit it to one
  connection or address.

**Wi-Fi**

- **Saved networks are for everyone on the computer**, and anyone can forget
  them.
- **A wrong password looks like any other failure.** If joining fails, check the
  password first, then move closer. A network that fails in quick settings isn't
  saved, but one you added in Settings is.
- **You can join a hidden network only when it's in range.** Your computer says
  the network's name aloud while it looks for it, as every computer does.
- **Work networks that sign in with a certificate** (EAP-TLS), or that use their
  own private certificate authority, can't be set up in Settings. An
  administrator can write a file for one in `/config/wifi`, in iwd's format.
- **Your user name on a work network isn't hidden**: it's sent before the
  encrypted part starts.
- **Plugging in a Wi-Fi adapter** drops every Wi-Fi connection for a moment.

**VPN**

- **A VPN that signs in through a web page doesn't work.** That includes single
  sign-on, and some GlobalProtect and AnyConnect networks. A one-time code
  usually works, typed as the password.
- **IKEv2 signs in with a name and password only**, not a certificate or smart
  card.
- **A VPN isn't connected for you.** Connect it after each start.
- **If a VPN drops, your traffic goes on without it**, over the ordinary
  connection.
- **The VPN's own settings decide** whether all your traffic goes through it, or
  only what's meant for that network.

**Shared folders**

- **A network drive isn't remembered** the next time you sign in.
- **Very old devices that share only with SMB 1** can't be opened.

**SSH**

- **Limited accounts, and the live session, can't sign in.**
- **The all-powerful `root` account can't sign in**, here or anywhere. Use
  `transom admin` commands as yourself.
- **Switching off or restarting over SSH** needs an administrator's password.
- **Programs with windows can't be shown** on the other computer (X11
  forwarding).

**Remote desktop**

- **It works from your home network only.** From elsewhere, connect a VPN into
  your home network first.
- **No sound, shared clipboard, drives or printers** come through yet.
- **Video and games are slow**, and colours can be slightly off.
- **The size is set when you connect**, up to 3840×2160. To change it, close the
  window and connect again at the new size.
- **No screenshots or screen sharing** from inside it. Take the picture on the
  computer you're sitting at.
- **Connections that insist on Network Level Authentication are refused.**
- **The Windows key and Alt+Tab stay on the other computer** unless its program
  sends them. In Remote Desktop Connection, that's under **Local Resources**,
  **Keyboard**.
- **Accounts without a password can't connect**, which includes the live session
  and Guest.
