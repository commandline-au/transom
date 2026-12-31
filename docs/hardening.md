# Hardening review (roadmap step 16)

(Windows programs the person runs themselves, which this review leaves
to bottles, have their own layers from R12: the first-run check, trial
mode, the ransomware tripwire and File history: `security.md`.)

The review of Transom's defences: kernel settings, lockdown, service
accounts, sandboxes and what is reachable from outside. Each finding is
fixed or written down here. First pass 2026-11-19, in the test VM; step 15
(real hardware) and new features add to it.

## Kernel settings (fixed 2026-11-19)

Transom has no systemd, whose defaults set several of these on other
systems; transom-init now sets them at every start, before the network
comes up (`HARDENING` in `src/transom-init/src/main.rs`). Test:
`hardening`.

| Setting | Was | Now | Why |
|---|---|---|---|
| `fs.protected_symlinks`, `fs.protected_hardlinks` | 0 | 1 | links in shared folders (`/tmp`) can't trick a program into writing where its owner didn't mean |
| `fs.protected_fifos`, `fs.protected_regular` | 0 | 1 | the same for pipes and files left in shared folders by someone else |
| `kernel.kexec_load_disabled` | 0 | 1 | no booting another kernel from the running one, which would sidestep the verified system image |
| `kernel.kptr_restrict` | 0 | 1 | kernel addresses hidden from programs that aren't root |
| `net.core.bpf_jit_harden` | 0 | 2 | BPF programs compiled with blinded constants |
| `dev.tty.ldisc_autoload` | 1 | 0 | no terminal line disciplines loaded on request (a past source of kernel bugs) |
| `kernel.core_pattern` | `core` | `\|/usr/bin/false` | no core dumps: a crashing program leaves no `core` file behind |
| `net.ipv4/6 ... accept_redirects`, `secure_redirects` | 1 | 0 | a computer, not a router: ICMP redirects ignored |
| `net.ipv4 ... send_redirects` | 1 | 0 | and none sent |
| `net.ipv4 ... rp_filter` | 0 | 2 (loose) | replies only on a way they could have come; loose, so VPNs and several connections still work |

Already as they should be: `kernel.dmesg_restrict` 1,
`kernel.yama.ptrace_scope` 1 (a program can debug only its own children),
`kernel.unprivileged_bpf_disabled` 2, `kernel.perf_event_paranoid` 2,
`kernel.sysrq` 0, `kernel.randomize_va_space` 2, `fs.suid_dumpable` 0,
`net.ipv4.tcp_syncookies` 1, `vm.unprivileged_userfaultfd` 0, source routing
off.

Left as they are, on purpose:

- **Unprivileged user namespaces stay on**: bottles, Flatpak (bubblewrap)
  and Chromium's sandbox are built on them; turning them off would need a
  setuid helper, which Transom doesn't have (accounts.md).
- **io_uring stays on** (`kernel.io_uring_disabled` 0): some programs and
  games use it. It has had kernel bugs; it can be switched off later if
  nothing Transom runs needs it.

## Kernel lockdown (decided 2026-11-19: off, hibernation kept)

The kernel supports lockdown, now visible at `/sys/kernel/security/lockdown`
(securityfs is mounted at start): it is **none**. Its **integrity** mode
would stop even root from changing the running kernel (unsigned modules,
`/dev/mem`, kexec of unsigned kernels), the strongest guard of the verified
image. But it also **switches off hibernation**, which Transom uses
(`[power] critical_action = hibernate` by default) and the laptops rely on.
The maintainer chose hibernation (2026-11-19), so lockdown stays off. The
verified image (dm-verity), no kexec and signed modules still guard the
system; what lockdown alone would add is stopping root itself from
changing the running kernel.

## Services and their accounts (reviewed)

Each runs in its own cgroup (system-ini.md). As each runs (checked in the
VM):

| Runs as | Service |
|---|---|
| its own account | the Freelancer server (`freelancer`), File sharing's discovery (`wsd`), D-Bus (`dbus`), DHCP's workers (`dhcpcd`), time (`chrony`), discovery (`avahi`), the Web role (`web`, keeping only the right to use ports below 1024) |
| its own account, R12 | the list service (`seclists`: downloads the lists of known harmful programs and dangerous sites, `security.md`) |
| root, by design | transom-init, transom-login (signs people in), transom-authd (the only way to change the system), seatd (hands screens and input to the desktop), udev (devices), transom-volumes (mounts drives), transom-powerd (power settings in /sys), transom-guard (R12: the ransomware tripwire watches every filesystem with fanotify and freezes bottles; File history mounts the backup drive and reads everyone's files) |
| root, as upstream runs them | Samba (it signs each person in and acts as them; sandboxed), CUPS's scheduler (its filters and drivers run as `cups`), iwd (Wi-Fi), DHCP's privilege-separation parent, SSH's listener (off by default) |

**Sandboxed services** (2026-11-19): a service can be given the only
places it may read and change (`readable`, `writable`: Landlock, with no
new privileges; system-ini.md). Sandboxed so far, each reading only the
system's programs and settings and changing only its own state:

| Service | May change | Tested by |
|---|---|---|
| Web role (Caddy) | its state (`/data/roles/web`) | `role-web` (a link in the site to a file outside it isn't served) |
| time (chrony) | its drift file and socket | `net-basic` |
| discovery (avahi) | its run folder | `hw-print` (finds the printer) |
| File sharing (Samba, root: it acts as each person) | people's folders (`/users`), its sharing passwords and state | `role-files` |
| File sharing's discovery (transom-wsd, as `wsd`) | nothing | `role-files` |
| game servers (as `gameservers`) | their own folder | `gameserver` |
| remote desktop (root) | not sandboxed: it starts people's sessions, as the sign-in does (`remote.md`) | `remote-desktop` |
| update check (root: notes for the desktop) | only when it looked and what it found | `update-ab` |
| list service (R12, as `seclists`) | only the lists (`/config/security/lists`); reads the settings | `security-firstrun`, `jalousie-dangerous` (the lists' form) |
| Media server (Jellyfin, as `jellyfin`) | its state; its program and ffmpeg are root's; reads people's folders and other drives as far as their permissions let it | `role-media` |
| Freelancer server (as `freelancer`) | its state (the database); its program and game data are root's | `role-freelancer` |
| network (dhcpcd, with its hook scripts) | its leases and run folder, the DNS servers file, the network settings in `/proc/sys/net` | `net-basic`, `net-ssh` |
| Wi-Fi (iwd) | the saved networks (`/config/wifi`), the radio switch | `net-basic` (it runs) |
| printing (CUPS, with its filters and backends) | its printers (`/config/cups`), queue and state, `/tmp` (its PDF filter writes there, whatever CUPS tells it), USB printers (`/dev/bus/usb`) | `hw-print` (prints a page) |
| USB printers (ipp-usb; only while one is plugged in) | its state (`/var/ipp-usb`), USB devices (`/dev/bus/usb`); it answers this computer alone (its port is open on every address, but it drops any connection that isn't to 127.0.0.1 or ::1, and the firewall lets none in) | `usb-printer` |

A sandboxed service that may read `/etc` may also read the files `/etc`'s
links lead to outside it: the DNS servers file, the hosts file, the time
zone and the machine id (all in `/run/transom`). Landlock checks the file a
link leads to, so until 2026-11-20 no sandboxed service could look up a
name: the time service never set the clock (found on the Dell M4700, whose
clock had gone back to 2018; the VMs' clocks are right from the start, so
no test noticed). `hwtest-ssh` now checks that the time servers are looked
up.

**System call filters** (2026-11-19): `seccomp = strict` refuses (with
"operation not permitted", so a service carries on) what no service
needs: changing mounts, loading kernels or modules, BPF, tracing or
reading other processes, io_uring, swap, rebooting, raw I/O ports, the
kernel log, handle-based opens; 32-bit and x32 calls fail outright. On:
the Web role, file sharing and its discovery, the Freelancer and media
servers, time, discovery, printing, the network (dhcpcd) and the update
check (test: `hardening` checks four of them run filtered; the role and
network tests check they still work).

Left without a filter, on purpose: Wi-Fi (its start loads the kernel's
Wi-Fi module), SSH (the filter would carry into people's sessions), and
the services that manage the computer itself (init, authd, the sign-in,
udev, seatd, volumes, power, and from R12 transom-guard, which needs
fanotify, `open_by_handle_at` and mounting: `security.md`). The list
service (R12) runs filtered, as `seclists`. iwd's sandbox is checked only for starting
(the VM has no Wi-Fi): real Wi-Fi is for the laptops (step 15). A
printer on the old parallel or USB printer-class device (`/dev/usb/lp*`)
rather than through libusb isn't reachable from the sandbox; CUPS uses
libusb for USB printers.

**Each service account has a group of its own** (R12): an account's
group is its own, named after it, and `defaults/accounts.ini` refuses a
service account whose group number is another group's. Until R12 the
StepHub account (uid 91, no gid of its own) had the seat group's number as
its group, so it could have used seatd, which hands out screens and input
devices; the game servers' account (uid 90) had the network group's. They
now have groups 93 and 94, and their files on the data disk are moved to
those groups at the first start after the update (only their own files with
the old group; logged by transom-init). Tests: the unit test
`service_accounts_have_their_own_groups`, and `role-stephub` (the groups,
and old-group files moved at the next start).

## Programs (reviewed)

- **No setuid or setgid programs** anywhere on the system (test:
  `hardening`; the bottle sandbox, Flatpak and Chromium's sandbox all use
  user namespaces instead).
- **Windows programs** run in bottles: namespaces, Landlock and seccomp
  (bottles.md).
- **Flatpak apps** run in bubblewrap with Flatpak's own seccomp filter
  (flatpak.md).
- **Web pages** run in Chromium's sandbox (browser.md).

## Reachable from outside (reviewed)

- **The firewall drops everything coming in** unless a setting opens it
  (`transom firewall` lists what is open and why): SSH and the Web role
  only when switched on, mDNS answers while local discovery is on; File
  sharing, Media, the Freelancer server, game servers and the remote
  desktop only while switched on, and only for the home network.
- **Listening**: DHCP (68, 546), mDNS (5353) and CUPS (631 on this computer
  only); nothing else by default. Test: `attack-surface` (2026-11-20) fails
  if anything else listens on a default system with the desktop up, if a
  setuid or setgid program appears, or a world-writable folder lacks the
  sticky bit.
- **The hardware test disc** (`hardware-testing.md`) is the one image
  where SSH is on from the start and root may sign in, with the
  developer's key only; it is for test machines and never a release.
  Every other image keeps `PermitRootLogin no` and root's account locked.
- **transom-guard's socket** (R12, `/run/transom/guard.sock`) is open to
  every account (not to bottles, whose `/run` is their own): it checks who
  asks (SO_PEERCRED), answers only about the asker's own frozen programs
  and files (an answer for another person's bottle, or a restore of a file
  that isn't the asker's, is refused), limits each account to 16
  connections and a request line to 64 KB.
- **Local doors**: transom-authd's socket is open to every account, but
  checks who asks (SO_PEERCRED) and asks for a password on the secure
  prompt; Game Mode and the vault key are only for programs in the
  desktop of the person at the computer.
