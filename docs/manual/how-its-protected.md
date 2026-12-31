# How Transom is protected

This chapter is for the curious, and for anyone deciding whether to trust
Transom with something that matters. You don't need it to use the computer. What
you can do yourself is in [Staying safe](safety.md).

## The system is sealed

Transom itself is one read-only image. No program can change it while it runs.

Each piece is checked as it's read, against a fingerprint fixed when Transom was
built. If the disk is damaged, or someone has altered the image, Transom won't
start from it.

With Secure Boot on, the chain begins in the PC: it checks the starter, which
checks Transom's kernel, which checks the image. Updates are signed too. Transom
refuses one that isn't signed by us, or that's older than what you have.

## Changing the system takes a password

One small program makes every change to the system, and it asks first. There's
no other way in: no `sudo`, no hidden administrator account, and no program that
gains extra rights by being run.

The question takes over the screen. The desktop darkens, and no program can draw
over it, read what you type, or press its buttons. The password is asked for
every time.

The `root` account is locked. Nobody can sign in with it, at the computer or
from outside.

Every request is written down, with who asked and who approved:
`transom log authd`.

## Programs are kept apart

| What | What holds it in |
|---|---|
| Windows programs | Each has its own space, and sees only what it's allowed to: see [Windows programs](windows-programs.md) |
| Linux apps | Flatpak's sandbox: see [Linux apps](linux-apps.md) |
| Web pages | Chromium's sandbox, inside Jalousie |
| Transom's services | An account of their own where they can, and a list of the only files they may read and change |

The services that face the network are held in most tightly: the web, file
sharing, media and game server roles, printing, finding devices, the clock,
network addresses, and looking for updates. Each can change only what its job
needs. They're also refused powers an ordinary service never needs, such as
loading drivers or looking inside other programs.

Some parts can't be boxed in, because their job is to manage the computer:
starting it, signing people in, making approved changes, drives, power, and
watching for ransomware. Remote desktop is another, because it starts a person's
whole desktop.

`transom ps` shows every running program and what started it. Anything Transom
didn't start is marked *unknown*.

## What's open to the network

Nothing can connect in, with one exception: `udp/5353`, which finds printers and
other computers on your own network. Whatever you turn on opens its own port,
and closes it when you turn it off. `transom firewall` lists them all, with the
reason for each.

Server roles other than the web answer private addresses only, which means your
home network.

On networks that use IPv6, your address doesn't give away your network card's
number, and it's different on each network.

## What you plug in

- **A USB drive with a Linux file system** isn't opened until you double-click
  it, the first time. Such a drive can be made to attack a computer as it's
  opened.
- **A new disk inside the computer** needs an administrator's approval.
- **The disk with your files** is always the one Transom started from. A USB
  stick made to look like it is ignored.

## What Transom sends

Transom collects nothing about you. It has no online account, and reports go
nowhere until you send them yourself. What it does fetch:

| What | From | To stop it |
|---|---|---|
| The time | `pool.ntp.org` | **time**, in **Settings**, **Startup** |
| Updates | the address in **Settings**, **Updates** | **Look for updates** |
| Lists of dangerous sites | `phishing.army` and `cdn.jsdelivr.net` | **Download the lists**, in **Settings**, **Security** |
| More of those, and harmful programs | `abuse.ch`, once you've given it a key | the same |
| The weather | `api.met.no`, only while the Weather widget is on your desktop. It's told the place you chose. | Remove the widget |
| Linux apps | `dl.flathub.org`, when you use **Software** | |

Apps and websites make connections of their own. For the browser, see
[Jalousie](browser.md).

## Report a weakness

Please tell us before you tell anyone else: see *Report a problem* on the
website.

## Limits

- **An administrator can do anything**, including in `transom admin shell`.
  Protect that password, and use a standard account for daily work if others use
  the computer.
- **In Terminal and over SSH, the password question is text.** Another program
  of yours could imitate it. On the desktop, it can't.
- **Someone with the computer in their hands** can read a disk that isn't
  encrypted, and set a new password with a Transom stick. Encrypt the disk to
  prevent both.
- **The copies of Transom aren't encrypted**, only your files, programs and
  settings. They're the same for everyone.
- **With Secure Boot on, the PC also accepts Fedora's software**, because
  Transom uses Fedora's starter, which trusts Fedora's key.
- **Anyone signed in can use Bluetooth**, even over SSH.
- **Without Secure Boot, someone with the computer in their hands** could
  replace Transom itself with something that looks the same.
- **Someone with full control of the running system could change the kernel in
  memory.** Linux can forbid that (*lockdown*), but then the computer couldn't
  hibernate. The change wouldn't survive a restart.
- **Two parts of the kernel that have had flaws before are left on**, because
  programs need them: unprivileged user namespaces, which the sandboxes are
  built on, and io_uring, which some games use.
- **StepHub isn't in Transom's sandbox**: see [Server roles](servers.md).
- **Wi-Fi and SSH run without the filter on system calls**, though Wi-Fi can
  still change only its own files.
