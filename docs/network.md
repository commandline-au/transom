# Network, firewall and remote access

Roadmap step 5; design 3.4. Everything here is set in `system.ini` (see
`system-ini.md` for how settings work). `transom network` and
`transom firewall` show what is in use.

## How it fits together

| Startup item | Program | What it does |
|---|---|---|
| `generate` | `transom generate` | Writes the files below from `system.ini` into `/run/transom/generated` |
| `firewall` | `nft` | Loads the firewall rules |
| `dbus` | `dbus-daemon` | System message bus (Wi-Fi needs it) |
| `network` | `dhcpcd` | Addresses, routes and DNS for every wired and Wi-Fi interface |
| `wifi` | `iwd` (via `/usr/lib/transom/wifi-start`) | Wi-Fi |
| `time` | `chronyd` | Network time |
| `discovery` | `avahi-daemon` | Finds printers, scanners and other computers on the local network (mDNS) |
| `sshd` | `sshd` | SSH server; **off** until switched on |

The generated files are `firewall.nft`, `dhcpcd.conf`, `chrony.conf`,
`sshd_config`, `iwd/main.conf`, `hosts` and `hostname`. Each starts with a note that it comes
from `system.ini`, and gives the file and line of the settings it uses. They
are rewritten at every start, so editing them achieves nothing; change
`/config/system.ini` instead (`transom admin config set ...`).

## Addresses and DNS: [network]

| Setting | Default | Meaning |
|---|---|---|
| `dhcp` | `yes` | Get addresses by DHCP (IPv4) and router adverts/DHCPv6 (IPv6) on every interface. `no` = only interfaces with their own section. |
| `dns` | `auto` | `auto` uses the DNS servers DHCP offers. A list (`1.1.1.1, 9.9.9.9`) is used instead. |
| `time_servers` | `pool.ntp.org` | Where the clock is set from. A name containing `pool` is used as a pool (several servers). |

One interface:

```ini
[network.enp1s0]
address = 192.168.1.10/24
gateway = 192.168.1.1
```

| Setting | Meaning |
|---|---|
| `address` | Fixed address with its prefix length. With it, DHCP is off for that interface unless `dhcp = yes`. |
| `gateway` | Default route for it. |
| `dhcp` | `yes` or `no`; defaults to `no` when `address` is set, otherwise `yes`. |

**Quirks and limits**

- **Interface names** are stable names from the hardware's position (for
  example `enp1s0` for wired, `wlp2s0` for Wi-Fi), so they don't swap when a
  card is added. `transom network` lists them. Devices with no fixed
  position (some USB adapters, simulated radios) keep the kernel's names,
  such as `wlan0`.
- **Virtual interfaces** of containers and VMs (`veth*`, `docker*`,
  `virbr*`, `br-*`) and loopback are left alone.
- Network settings take effect at the next start.
- **No address by itself** (link-local 169.254.x.x) when DHCP fails: an
  interface without an answer simply has no IPv4 address. This avoids the
  confusing half-working state such addresses cause.
- **No duplicate-address check:** dhcpcd uses the address the DHCP server
  offers at once, without first asking whether another machine already has
  it. That saves about 5 seconds at every start. The DHCP server is what
  keeps addresses unique; a machine with the same address set by hand would
  clash.
- IPv6 addresses don't reveal the network card's hardware address: they
  are "stable private" addresses (RFC 7217), the same on one network but
  different on each.
- **.local names** (`printer.local`, another computer's `NAME.local`) are
  looked up on the local network over mDNS while discovery is on; this
  computer answers to its host name plus `.local`. While discovery is on,
  names ending in `.local` aren't sent to DNS servers, so on a company
  network that uses `.local` in its own DNS those names aren't found
  (`discovery = no` sends them to DNS again).

## Wi-Fi

Click the network icon at the right of the taskbar: quick settings has a
**Wi-Fi** tile (on computers with Wi-Fi). The tile switches the radio on
and off; its arrow opens the list of networks in range, strongest first,
with a padlock on the secured ones. Click a network to join it: a secured
one asks for its password in the panel the first time. Click the joined
network to leave it, and the cross next to a saved one to forget it (its
password, and joining it by itself).

- **Enterprise networks** (WPA2-Enterprise, 802.1X: work, university,
  eduroam) show as "Enterprise: sign in with your user name". Clicking one
  asks for the way it signs in (**PEAP**, the usual one, with MSCHAPv2
  inside; or **TTLS**, with PAP inside), your user name and password, and
  optionally the **server name** to check (from your IT department, such
  as `radius.example.org`). From R12.
- **Hidden networks** (which don't broadcast their name): **Hidden
  network** at the end of the list asks for the name, the kind (Open,
  Password or Enterprise) and what that kind needs. From R12.

**Settings, Wi-Fi** (R12; `transom-settings wifi`) lists the saved
networks (for everyone on the computer), whether in range or not, with the
kind, whether it is hidden and when it was last joined; each has
**Connect automatically** (off: it is joined only when chosen in quick
settings) and **Forget**. **Add a network** saves one before it is in
range (or a hidden one): its name, its security (Open, Password,
Enterprise PEAP, TTLS with PAP, TTLS with MSCHAPv2), the user name,
password and server name as needed, *Hidden* and *Connect automatically*.
It is joined at once if it is in range (iwd by itself would wait for its
next look round, minutes away once nothing has changed for a while), and
otherwise by itself when it comes in range.

Wi-Fi is iwd. Saved networks and their passwords are kept in
`/config/wifi`, readable only by root (one file per network, in iwd's
format). With a data disk they survive restarts, and Transom joins them by
itself when they're in range. From the terminal, use `iwctl`:

```
iwctl station wlp2s0 scan
iwctl station wlp2s0 get-networks
iwctl station wlp2s0 connect "Home Network"     (asks for the password)
iwctl known-networks list
```

**Quirks and limits**

- **Joining a Wi-Fi network needs no authorisation**, as on Windows. Every
  user account is in the `network` group, which may use iwd. An enterprise
  network, or one added in Settings, needs its settings written to
  `/config/wifi`; transom-authd does that without asking for a password
  when the request comes from someone at the computer (`wifi-save`; over
  SSH it needs an administrator). Saved networks are for everyone on the
  computer, as Windows' are by default, and anyone at it can forget them.
- **An enterprise network's server isn't checked unless a server name is
  given**: without one, Transom (iwd) takes whichever server answers with
  any certificate, so a fake access point of the same name could collect
  the password (as Windows' "don't validate" or Android's "Do not
  validate"). Windows instead shows the certificate the first time and
  asks; iwd has no such question. With a server name, the server's
  certificate must come from an authority the system trusts
  (`/etc/ssl/certs`) and carry that name (`*.example.org` matches any one
  name under it). A network whose server uses its own private authority
  (common at universities and companies) can't be checked yet: there is no
  way to add an authority's certificate from the desktop (a file in
  `/config/wifi` in iwd's format can name one: `EAP-PEAP-CACert`).
- **Only PEAP (MSCHAPv2 inside) and TTLS (PAP or MSCHAPv2 inside)**:
  certificate sign-in (EAP-TLS), PEAP with GTC, and an anonymous outer
  identity (the user name is sent as it is before the encrypted part
  starts) need a file in `/config/wifi` written by hand (iwd's format,
  `man iwd.network` upstream).
- **A sign-in that fails isn't saved**: a network saved from quick
  settings that then can't be joined (a wrong password, say) is forgotten
  again, so the next click asks afresh. One added in Settings is kept
  whatever happens; forget it there if it was wrong.
- **Wrong passwords aren't told apart from other failures**: iwd only
  says the network couldn't be joined (a wrong password, a refused
  certificate check, a weak signal).
- **A hidden network can be joined only while it is in range** from quick
  settings, and only when iwd has seen a hidden access point of its kind
  ("out of range" otherwise); Settings' *Add a network* saves it for later.
  A hidden network's name is sent out by the computer while it looks for
  it, as on every system.
- iwd only sets up the Wi-Fi link. Addresses come from dhcpcd, as for wired
  networks.
- **Plugging in a Wi-Fi adapter while Transom runs restarts iwd** (a device
  rule does this), so every Wi-Fi connection drops for a moment and
  reconnects. iwd can otherwise miss an adapter that appears while it runs.
- The kernel's Wi-Fi support is loaded at start-up even on a computer with
  no Wi-Fi (about 1 MB of memory). Set `wifi = no` under `[startup]` to save
  it.
- The live disc forgets networks at shutdown, like everything else
  without a data disk.
- Tests: `wifi-picker`, `wifi-enterprise` (an enterprise and a hidden
  network from quick settings, on hostapd's own EAP server:
  `tests/vm/make-wifi-disk.sh`), `settings-wifi`.

**Ethernet and Wi-Fi both connected:** both get an address, and Ethernet's
route comes first (a lower metric), so traffic goes over the cable while it
is plugged in, and over Wi-Fi as soon as it isn't. The tray shows the
connection in use: Ethernet, "Wi-Fi also connected" (from the sixth update;
it showed Wi-Fi whenever Wi-Fi was connected, which looked as if the cable
had stopped working).

## VPN: [vpn.NAME]

A VPN connects this computer to another network through the internet (an
office's, a VPN provider's), as Windows' VPN settings do (R14). An
administrator sets one up for everyone on the computer; anyone signed in
connects it from **quick settings** (the VPN tile, shown once a VPN is set
up) or **Settings, VPN**, or `transom vpn connect NAME`.

Four kinds:

| Kind | For | Set up with |
|---|---|---|
| WireGuard | VPN providers, home routers, many newer company VPNs | its `.conf` file |
| OpenVPN | VPN providers, many company VPNs | its `.ovpn` profile (certificates inside it) |
| IKEv2 | Windows Server and other company VPNs, built into Windows | the server's name, and its CA certificate if IT gives one |
| OpenConnect | Cisco AnyConnect, Palo Alto GlobalProtect, Fortinet, Pulse/Ivanti, Juniper, Array | the server's name and kind |

```
transom admin vpn add home --type wireguard --file ~/Downloads/home.conf
transom admin vpn add office --type openconnect --server vpn.example.com --protocol gp --user alice
transom admin vpn add corp --type ikev2 --server vpn.corp.example --file corp-ca.pem
transom vpn                      the VPNs and whether each is connected
transom vpn connect office       asks for the name and password it needs
transom vpn disconnect office
transom admin vpn remove office
```

Settings, VPN does the same (*Set up a VPN*: an administrator is asked).

| Setting | Meaning |
|---|---|
| `type` | `wireguard`, `openvpn`, `ikev2` or `openconnect` |
| `server` | IKEv2 and OpenConnect: the server's name or address |
| `user` | The name to sign in with (asked when connecting if not given) |
| `protocol` | OpenConnect: `anyconnect` (default), `gp`, `fortinet`, `pulse`, `nc` or `array` |
| `remote_id` | IKEv2: the server's identity, if not its name |
| `sign_in` | OpenVPN: `yes` if its profile needs a name and password (set when it's added, as only root may read the profile) |

The secret parts (WireGuard's keys, OpenVPN's profile, a certificate) are
kept in `/config/vpn`, readable by root only; system.ini holds the rest, so
managed mode can set VPNs up for an organisation's computers (`accounts.md`,
Managed mode; the files then go there too).

**How it works**: transom-authd runs the VPN's own program as root for
whoever asks (WireGuard's `wg-quick`, `openvpn`, `openconnect`, or
strongSwan's `charon` and `swanctl` for IKEv2) and keeps each connection's
state in `/run/transom/vpn`. The VPN's DNS servers are used while it is up
(through openresolv, which dhcpcd uses too), so the other network's names
are found; passwords go to the VPN program only, never to a file that stays.
authd's log records who connected which VPN.

**Quirks and limits**

- **Sign-in in a web page isn't supported**: company VPNs that sign in
  through a browser page (single sign-on, Duo prompts in a page, some
  GlobalProtect and AnyConnect setups) can't connect; a name, password and
  a one-time code typed as the password usually work.
- **IKEv2 signs in with a name and password (EAP-MSCHAPv2)**, checking the
  server's certificate against the CA file given; machine certificates
  and smart cards aren't supported yet, and without a CA file the server's
  certificate must be from one strongSwan already trusts.
- **No "always on" or connect-at-start** yet: a VPN is connected by hand,
  and disconnects when the computer restarts.
- **No kill switch**: if the VPN drops, traffic goes on over the normal
  connection (Windows doesn't block it either, without settings of its
  own).
- **All traffic goes through the VPN** when the VPN's own settings say so
  (WireGuard's `AllowedIPs = 0.0.0.0/0`, OpenVPN's `redirect-gateway`);
  otherwise only its own network does, as the VPN's file decides.
- Tests: `vpn-wireguard`, `vpn-openvpn` (each to a server in the test
  VM's own network namespace); IKEv2 and OpenConnect are tried on real
  networks only.

## Firewall: [firewall]

**All incoming connections are blocked** unless allowed. Outgoing
connections are open. Replies to connections the computer made itself are
always let back in.

| Setting | Default | Meaning |
|---|---|---|
| `allow` | (nothing) | Ports to open: `tcp/8080, udp/27015-27030` |
| `ping` | `no` | Answer ping (ICMP echo), as Windows does with its firewall off |

Turning SSH on opens its port too, and local network discovery (on by
default, for finding printers and scanners: `hardware.md`, Printing) opens
udp/5353 for mDNS. Server roles open their own ports while they are on
(`roles.md`); File sharing's are for the **home network only**: only
private and link-local addresses (10/8, 172.16/12, 192.168/16, 169.254/16,
fc00::/7, fe80::/10) may reach them. `transom firewall` lists every open
port and why it is open:

```
  tcp/2200           [firewall] allow (/config/system.ini:9)
  tcp/22             SSH is on: [startup] sshd (/config/system.ini:2)
  udp/5353           Local network discovery is on: [startup] discovery (/usr/lib/transom/defaults/system.ini:43)
  tcp/445            File sharing is on: [startup] files (/config/system.ini:3) (home network only)
```

**Quirks and limits**

- **Always let in:** loopback, replies, the ICMP and ICMPv6 messages IPv6
  and error reporting need (neighbour discovery, router adverts, "too big",
  "unreachable"), and DHCPv6 replies from the local link.
- **Forwarding** (routing between interfaces) is blocked. Game-server
  containers will open what they need in roadmap step 12.
- **mDNS (udp/5353) is open on every network while discovery is on**, public
  Wi-Fi included, as on Windows with network discovery on. Avahi answers
  only computers on the same local network, and says only that this
  computer is there; it announces no shared files or printers. On networks
  you don't trust, `transom admin config set startup discovery no` closes
  it (network printers are then no longer found).
- A port allowed in `[firewall]` is open on every interface. Limiting by
  interface or source address isn't possible yet.
- After `transom admin config set firewall allow ...`, the new rules apply at
  the next start, or at once with `transom service restart firewall`.

## SSH: [remote]

SSH is off by default. To switch it on:

```
transom admin config set startup sshd yes
transom service start sshd
```

| Setting | Default | Meaning |
|---|---|---|
| `ssh_port` | `22` | Port the server listens on (opened in the firewall automatically) |
| `ssh_passwords` | `yes` | Allow signing in with a password; keys in `~/.ssh/authorized_keys` always work |

**Quirks and limits**

- **root can't sign in over SSH** (or anywhere). Administrators sign in as
  themselves and use `transom admin ...`, which asks for their password in
  the SSH terminal. Use `ssh -t` when running such a command directly
  (`ssh -t robin@box transom service restart sshd`), so there is a terminal
  to ask on.
- **The live account can't sign in over SSH**, because it has no password.
- **SSH sessions are remote**: switching off or restarting from one needs
  authorisation, unlike at the computer itself.
- **Host keys** are made on first start and kept in `/config/ssh`. Without
  a data disk they are new at every start, so clients warn that the
  computer's key has changed.
- No PAM and no Kerberos. Passwords are checked against Transom's own
  accounts. `transom ps` shows SSH users' programs as "SSH session of
  NAME".
- SFTP works (`sftp`, and file managers that use it). X11 forwarding
  doesn't.

## Time

chrony sets the clock from `time_servers` and keeps the hardware clock in
step. Only programs on the computer itself may query it (`chronyc`). If the
clock is more than a second out at start-up, it is stepped at once rather
than slowly corrected.

- **The hardware clock is kept in UTC.** Windows keeps it in local time, so
  on a PC that also starts Windows, Windows shows the time out by the time
  zone's offset until it sets its own clock from the network.
- **A clock that is wrong at every start** (the year the PC's firmware was
  made, say) usually means the hardware clock's coin battery is flat. The
  clock is right once network time has set it, a few seconds to half a
  minute after the network comes up; before that, and without a network,
  secure websites and updates may refuse to work because of the date. The
  hardware report says when the clock is earlier than Transom itself
  (`clock: WARNING`) and whether network time has set it.

## ping and other tools

`ping`, `tracepath` and `arping` (iputils) work for every user without a
setuid program: Transom lets all users open ICMP sockets. `ip` and `ss`
(iproute2) show interfaces, routes and connections.
