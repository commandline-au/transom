# Staying safe

Transom itself is well protected: its system files are sealed, nothing changes
them without your password, and nothing from outside can connect to your
computer unless you allow it. What's left to worry about is a program you run
yourself. This chapter is about that, and about getting files back.

Most of it is on one page: **Settings**, **Security**.

## If a program is paused

If a Windows program changes, renames or deletes 30 of your files within 20
seconds, Transom freezes it and asks you what to do. Ransomware behaves like
that. So does an honest program that renames a whole folder of photos.

| Choose | When |
|---|---|
| **Stop it** | You didn't ask it to touch your files. This ends the program. |
| **Let it continue** | You asked for this, and it's doing it. It may ask again if it goes on. |
| **Always allow for this program** | It does this often, and you trust it. |

The program stays frozen until you answer, so take your time. **Settings**,
**Security** lists what was paused, and **Watch again** there undoes *Always
allow*.

If files were damaged, get them back from File history, if you've set it up.

## Check a program before you run it

Transom checks who signed a Windows program before it first runs, and starts an
unsigned one in *trial mode*, where it can't see your files: see
[Windows programs](windows-programs.md).

The check on its own tells you who made a program, not that it's good. Trust a
program because you know where it came from.

**A list of known harmful programs** can be added to the check. It comes from
abuse.ch, which is free for personal use but asks each user for their own key:
get one at `https://auth.abuse.ch/`, and enter it in **Settings**,
**Security**. Until then, Transom checks signatures alone.

## Set up File history

File history keeps past versions of everyone's files on a USB drive. You need a
drive you can leave plugged in, or plug in often.

**The drive is erased when you choose it**, even if it was used for this before.

1. Plug in the drive.
2. Open **Settings**, **Security**, and pick the drive from the list under File
   history.
3. Tick **Encrypt** and type a passphrase if you want it encrypted (below).
4. Press **Erase it and use it for File history**, and approve it.

While it's plugged in, your files are copied every hour. Transom keeps every
version for a day, one a day for a month, then one a week for as long as there's
room. When the drive fills up, the oldest go first. If a week passes without a
copy, Transom reminds you to plug it in.

The drive doesn't show in File Explorer. That's on purpose: if you can't see it,
neither can ransomware.

**Should you encrypt it?** If you carry the drive around, yes. If it stays at
home, weigh it up: you'd need the passphrase to open it on another computer, and
if you forget it, the copies are lost.

## Get a file back

Right-click the file or its folder in File Explorer and choose **Previous
versions…**. Pick one by its date. **Restore** puts it back and replaces the file
there now. **Restore beside it** keeps both, with the date in the old one's name.

For a whole folder, use **Settings**, **Security**, **Restore a folder…**.

## Dangerous websites

Jalousie, the built-in browser, warns you before opening a site known for
phishing or malware. Choose **Go back**. **Continue anyway** opens it until you
close the browser.

The lists are kept on your computer, so nobody is told which sites you visit.
They're refreshed every 12 hours.

## Antivirus

Transom doesn't come with a virus scanner. It limits what a bad program can
reach instead of reading every file you open, which would slow down an older
computer.

If you want to scan files, for example before sending them to someone on
Windows, install **ClamTk** from the Software app. It scans when you ask it to.

## For a school, shop or office

To allow only programs from publishers you choose, set these in **Settings**,
**Security** (or the `[security]` section of [system.ini](settings-file.md)):

- **Signed programs** to only trusted publishers' programs.
- **Trusted publishers** to the names as the check shows them, or a certificate's
  `sha256:` fingerprint for your own.

Every other program then starts in trial mode. With a limited account, it
doesn't start at all: see [Accounts](accounts.md).

## Commands

| Command | What it does |
|---|---|
| `transom security` | shows everything on the Security page |
| `transom security answer ID stop` | answers for a paused program (`stop`, `continue` or `always`) |
| `transom security allow-again NAME` | watches a program again |
| `transom admin security allow FILE` | lets a program on the harmful list run |

## Limits

- **Only Windows programs are watched** for fast changes to your files. Linux
  apps are held in by their own sandbox instead.
- **Only the program you start is checked**, not others it downloads and runs
  later. Trial mode holds those too.
- **A program in trial mode can use the internet.** It can send only what it can
  see: its own folder, and anything you copy to the clipboard.
- **On an exFAT drive**, changed files count, but renamed and deleted ones don't.
- **File history copies people's own folders only.** Other drives, installed
  programs and Transom's settings aren't included.
- **A big file that changes often fills the drive quickly**: it's copied whole
  each time.
- **Windows can't read the backup drive.** Any Linux computer can, with the
  passphrase if it's encrypted.
- **The list of paused programs** is forgotten when you restart. Programs you
  always allow aren't.
