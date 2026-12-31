# Security: Windows programs you run yourself (R12)

The design of R12's security thread (the maintainer's decisions of
2026-12-05; roadmap, "R12 security"). What each layer does, its settings,
what it contacts on the network and when, what is left out and why. Each
layer's section ends with its quirks and limits once built.

## Threat model

The system itself is already protected (`hardening.md`): a read-only system
image checked by dm-verity, signed A/B updates, no setuid programs,
services sandboxed with Landlock and seccomp, a firewall that drops
everything coming in. What isn't covered is **a Windows program the person
runs themselves**: a trojan, ransomware or an information stealer
downloaded by mistake. In a bottle (`bottles.md`) it can't touch the
system, other accounts or other bottles, but by default it may read and
change the person's Desktop, Documents, Downloads, Music, Pictures and
Videos, every other drive, and reach the network: exactly what ransomware
and stealers want.

R12 narrows that in seven layers:

1. **The first-run check**: who signed a program (its Authenticode
   signature, checked on this computer) and whether it is on a downloaded
   list of known harmful programs.
2. **Trial mode**: a program that isn't validly signed starts with only its
   own folder; the person can trust it later. Known harmful programs are
   refused.
3. **The ransomware tripwire**: a bottle that changes, renames or deletes
   many of the person's files in a short time is frozen, and the person is
   asked what to do.
4. **File history**: hourly versioned copies of the people's folders to a
   USB drive that bottles can never see.
5. **Dangerous sites in Jalousie**: phishing and malware sites warned
   about, from lists downloaded to this computer.
6. **One Security page** in Settings (and `transom security`) showing all
   of it.
7. **No bundled virus scanner**: left to the person, with a note on how to
   add one.

Out of scope: Linux programs the person runs themselves (Flatpak apps have
Flatpak's sandbox, `flatpak.md`; a native program run from Terminal is
the person's own, as on any Linux), the server roles (each sandboxed and
under its own account, `hardening.md`), and attacks on the system itself.

## 1. The first-run check

### What is checked, and when

- **A program run without installing it** (`transom-bottle portable`,
  double-clicking an `.exe` in File Explorer): before its first start, and
  again whenever its file has changed (its size, time or inode differ from
  the last check, kept in the bottle's `portable.ini`).
- **An installer** (`setup.exe`, a folder or program installed with
  *Install...*): before it runs. The administrator's approval prompt says
  what the check found.
- **An installed program**: its main program file on each start, if it
  has changed in the person's layer since it was installed or last checked
  (a program that updates itself).

The check reads the file on this computer only. Two parts:

- **The signature** (Authenticode, as Windows checks it): the file's hash
  must be the one signed; the signature must be the publisher's; the
  publisher's certificate must lead, through the certificates in the
  signature, to a root this computer trusts for code signing, each
  certificate valid at the time it was signed, the publisher's allowed to
  sign programs. When a time-stamping service vouches for the time
  (RFC 3161, or the older countersignature), that time is used, its own
  chain checked to a time-stamping root; otherwise now (so a signature
  whose certificate has since expired, without a time stamp, doesn't
  count, as on Windows). A certificate marked for "lifetime signing" counts
  only while it is valid. Nested signatures (dual SHA-1 and SHA-256
  signing) are tried in turn. A file with data after its signature is
  refused as invalid (Windows' strict check; the trick of CVE-2013-3900).
- **The known-bad list**: the file's SHA-256 looked up in a list of known
  harmful programs downloaded to this computer (below, "Lists").

The result is said plainly: **"signed by Publisher (certificate from
Issuer)"**, **"unsigned: it doesn't say who made it"**, **"its signature
doesn't check out: the file has been changed since it was signed"** (or
another reason), or **"on the list of known harmful programs"**.

Written in Rust, in a new crate `transom-trust` (DER, X.509, PE and
Authenticode, about 1,200 lines), on `ring` (already in Transom's builds,
through rustls) for the cryptography: RSA (PKCS #1 v1.5) and ECDSA (P-256,
P-384) with SHA-1, SHA-256, SHA-384 and SHA-512. **osslsigncode** was the
alternative (a C program verifying with OpenSSL): it would be a new
package and a new program run on untrusted files, and its default trust
file on Linux is the TLS bundle, which has no code-signing roots;
Transom's own check needs no new package, runs in the caller's process,
and is tested with signatures made by its own test code. Windows Installer
packages (`.msi`, OLE compound files) are checked too: their signature is
a stream in the package, over every other stream in signtool's order
(`msi.rs`). Checked against
real programs on the maintainer's Windows PC (not kept in the repository):
programs signed by Microsoft (roots 2010 and 2011), DigiCert's code-signing
CA, and Microsoft's Artifact Signing (Git for Windows, through Microsoft
Identity Verification Root Certificate Authority 2020), each with its time
stamp, all valid; six Windows Installer packages from its package cache (Microsoft's
.NET, Intel's, through Sectigo's and DigiCert's roots), all valid, and one
with a byte changed "changed since it was signed"; Internet Explorer's
files, signed through Windows' catalogs rather than in the file, unsigned.

### The trust store

Mozilla's CA bundle (the TLS roots Transom ships) has no code-signing
roots. Transom ships the roots **Microsoft's Trusted Root Program** trusts
for **Code Signing** and for **Time Stamping**, the store Windows itself
uses, in `/usr/lib/transom/codesign/code-signing.pem` and
`time-stamping.pem`:

- **From the Common CA Database's report** of Microsoft's program
  (`IncludedCACertificateReportForMSFTCSVPEM`, each root with Microsoft's
  key usages and its certificate). Its data is under the **Community Data
  License Agreement, Permissive 2.0**: "You may use, modify, and
  redistribute the data freely ... Attribution to the Common CA Database
  (CCADB) is required" (https://www.ccadb.org/rootstores/usage). The files
  carry that attribution, and `licences.md` lists it.
- **Plus Microsoft's own product roots 2010 and 2011**, which the report
  doesn't list (they are in Windows' own `authroot.stl`) but which most of
  Microsoft's software chains to; fetched from Microsoft's PKI site and
  checked against their published SHA-256 fingerprints.
- Roots with the status *Included* and *NotBefore* are taken; *Disabled*
  ones aren't. Root certificates are public data that every operating
  system and browser redistributes (Mozilla's under MPL-2.0, Debian's
  ca-certificates); nothing in them is Transom's to license.
- `tools/update-codesign-roots.py` makes both files (each root named, with
  its owner and fingerprint); it is run by hand before a release and the
  diff reviewed. 145 code-signing and 163 time-stamping roots on
  2026-12-05.
- The shipped store is never used for the tests: they make their own test
  root (below, "Testing"), given to the test VM through `[security]
  trusted_publishers`, as an administrator would.

**Quirks and limits**

- **Revocation isn't checked** (no OCSP or CRL requests: nothing is sent
  out). A certificate a CA revoked after a publisher's key was stolen is
  still trusted, as on a Windows PC that is offline. The known-bad list
  catches the programs signed with it once they are listed.
- **NotBefore roots are trusted fully**: Windows stops trusting
  certificates such a CA issued after a cut-off date, which the report
  doesn't give, so Transom keeps trusting them all until the root is
  disabled.
- **Programs signed only through Windows' catalogs** (Windows' own files)
  count as unsigned; they don't come as downloads.
- **RSA-PSS signatures** (rare in Authenticode) count as invalid.

## 2. Trial mode

| The check found | The program runs |
|---|---|
| a valid signature | normally, with its usual permissions (today's defaults, or its `app.ini`) |
| unsigned, or a signature that doesn't check out | in **trial mode** |
| on the known-bad list | **not at all**: refused with the reason (an administrator can override it) |

A **limited account** (R13, `accounts.md`) runs no program in trial mode:
it is told to ask an administrator to trust it first.

**In trial mode** a program has only its own folder (a portable program's
folder; an installed program's `C:\Programs\NAME` and its layer), and what
every bottle always has: fonts, printers, sound, the screen. No personal
folders (`folders = none`), no other drives (`drives = no`), no game
controllers or webcam. The person is told once, when it starts ("X runs in
trial mode: it isn't signed, so it can't see your folders or other drives.
If you trust it: right-click it in File Explorer, *Trust this program*").

**The network stays on in trial mode** (`[security] trial_network = yes`).
Installers download what they install, and many programs check for
updates or licences; without the network those would simply fail in trial
mode, and people would trust programs just to get them working, which
defeats it. The cost: an information stealer can phone home. But it can
only send what it can read, which in trial mode is its own folder (and
what any X11 program can see: the clipboard, and with XWayland other X11
programs' windows; `desktop.md`), not the person's documents, other
drives or browser (Jalousie keeps its profile and vault outside every
bottle). Ransomware can't reach files to encrypt. An administrator who
prefers it can set `trial_network = no`.

**Trusting a program** ("I trust this program"): File Explorer's
right-click on the program (*Trust this program*), the Security page's
list of programs in trial mode, or `transom-bottle trust FILE|NAME`.

- A **portable program** is the person's own: trusting it needs no
  administrator, and applies to their bottle of it (kept in its
  `portable.ini`, `trust = yes`).
- An **installed program** is everyone's: trusting it is an
  administrator's change (`transom admin bottle trust NAME`, the secure
  prompt), kept in its `app.ini` (`[trust] mode = trusted`).
- The decision is **per bottle and survives updates**: a program the
  person trusted stays trusted when its files change. Only a known-bad
  file is refused whatever was decided.

**A program in trial mode stays there when its file changes**, even if
the new file checks out (its own folder is writable to it: it could put a
signed program there beside a harmful library of its own, which the
signed one would load); only the person (or an administrator) trusts it.

**Trust follows the publisher's signature, not the file's hash.** A signed
program that updates itself stays normal as long as the new file is
validly signed (by anyone the store trusts; with `signed_programs =
listed`, by a listed publisher). A program that ran normally because it
was signed, and whose new file isn't, goes to trial mode, with a
notification saying so; trusting it then keeps it normal from then on.

**Installers.** While an installer runs it already sees only its own
folder (as drive `D:`) and the network (`bottles.md`); that stays. After
installing, **the bottle's mode follows the installer's signature**: a
validly signed installer vouches for everything it unpacks (an attacker
can't change what it installs without breaking its signature), and
SmartScreen judges installers the same way on Windows. For a folder or
program installed without an installer, the main program's signature
decides. Either way the installed program's own signature is recorded
too, for the update rule above.

**Administrators** (`[security]`, `system-ini.md`):

- `trusted_publishers`: publishers whose programs run normally, as a list
  of names (the certificate's common name or organisation, as the check
  shows it) or certificate fingerprints (`sha256:...`, of the publisher's
  certificate or of a CA certificate of theirs that their signatures
  include). A fingerprint also makes
  a signature count that leads to that certificate though it isn't in the
  shipped store: a company's own code-signing CA, or a developer's own
  certificate. A name only counts for signatures that already check out
  to the shipped store (a name alone is easy to copy).
- `signed_programs = normal` (the default: any valid signature runs
  normally) or `listed` (only `trusted_publishers`' programs run normally;
  every other program starts in trial mode until trusted). `listed` is the
  allow-list for a shop's or school's computers.
- **Known harmful programs** can be allowed by an administrator, after the
  secure prompt (`transom admin security allow FILE`; the Security page's
  *Allow*), kept by hash in `/config/security/allowed.ini`. The program then
  starts in trial mode or normally by its signature.

### How a publisher keeps its programs trusted across updates

For a publisher such as Command Line Automation, whose programs people run
on Transom:

1. **Sign every release** (programs and installers) with a code-signing
   certificate from a CA in Microsoft's program (Azure Artifact Signing,
   formerly Trusted Signing, chains to Microsoft Identity Verification
   Root Certificate Authority 2020, which Transom's store has), and **time
   stamp** each signature (Artifact Signing's certificates last three
   days; without the time stamp the signature stops counting with them).
2. Then every update, whether the program replaces itself in the person's
   layer or comes as a new installer, is checked again and stays normal:
   trust follows the signature, so new certificates (Artifact Signing
   issues them daily) and new file hashes change nothing.
3. **A business's own computers** can pre-trust the publisher: `[security]
   trusted_publishers = Command Line Automation Pty Ltd` (the certificate's
   name), or its fingerprint for an in-house CA; with `signed_programs =
   listed` only such publishers run normally.
4. An unsigned build (a developer's test build) starts in trial mode until
   the person trusts it.

## 3. The ransomware tripwire

A new root service, **transom-guard**, watches the people's folders
(`/users`) and other drives (`/volumes/*`) with fanotify (on the whole
filesystem: `FAN_MARK_FILESYSTEM` with `FAN_REPORT_DFID_NAME`, for
modify, rename and delete events; on drives whose filesystem can't report
names, such as exFAT, modifications only, by mount). Each event's process
is matched to its cgroup, and so to a bottle (`.../session-NAME/bottle-ID`,
`system-ini.md`).

**What counts**: a bottle changing, renaming or deleting a file that
existed before (each file once). **What doesn't**: new files (unzipping,
photo imports, a game's saves, a download), files a bottle made itself in
the last few minutes (save to a temporary file and rename), and the
program's own folder (an installed program's layer in
`AppData\Bottles`, a portable program's folder): updaters such as Steam's
or EVE's that live in their own folder don't count.

**When it trips**: when one bottle has changed, renamed or deleted
**30 different files in 20 seconds** (`[security] tripwire_files`,
`tripwire_seconds`). Ransomware works through hundreds of files a minute;
a person's own work in a Windows program (saving a document, a game's
saves, editing photos one by one) changes a handful. What can trip it in
normal use: a Windows program asked to rewrite or delete many existing
files at once (a batch rename, "replace originals" in a photo editor,
deleting a folder from inside the program); the prompt's *Let it continue*
and *Always allow* cover those.

**What happens**: transom-guard **freezes the bottle** (its cgroup's
`cgroup.freeze`: every process in it stops where it is) and asks the person
at the desktop, in a window above the others: *"Program X is changing many
of your files (N files in 20 seconds, such as ...). It has been paused."*
with **Stop it** (the bottle's processes are ended: `cgroup.kill`), **Let
it continue** (thawed; it trips again if it goes on), and **Always allow
for this program** (thawed, and the tripwire leaves this bottle alone for
this person from then on; undone on the Security page). The event is kept
for the Security page and `transom security`. File history (below) has
the files from before.

**Not watched**: services (StepHub, Samba, Jellyfin, the web role run
under their own accounts, sandboxed, and change files as their job) and
Flatpak apps and native programs (not bottles; Flatpak's own sandbox
limits their files). The tripwire is for Windows programs, where the
threat model is.

**Quirks and limits**

- **On a drive whose filesystem can't report file names** (exFAT, and
  some others), only changes to files are watched, not renames or
  deletions, and a file counts as new only if the filesystem records when
  it was made. FAT, NTFS and ext4 drives and the people's folders are
  watched fully.
- **A paused program stays paused until someone answers**, also when no
  desktop is there to ask (a session over SSH): `transom security`
  lists it, `transom security answer ID stop|continue|always` answers.
  Signing out ends it.
- **Let it continue** starts its count again: it is paused again if it
  carries on. **Always allow** is for that program (its bottle) and that
  person; the Security page's *Watch again* (`transom security
  allow-again NAME`) undoes it. It is kept in `/config/security/guard.ini`.
- **The events** (the last 100) are kept in memory: a restart forgets
  them, not the programs always allowed.
- **Files a bottle made in the last ten minutes are its own**: changing
  or deleting them doesn't count. A program that copies files in and then
  encrypts the copies isn't caught, but it hasn't touched the originals.

## 4. File history: versioned copies to a USB drive

The person (or an administrator) picks a USB drive as the **backup drive**
in Settings' Security page. From then on, **while it is plugged in**,
transom-guard copies the people's folders to it **every hour**
(`[security] backup_every`), keeping versions:

- **Each version is a folder** (`Transom File History/<computer>/<date and
  time>/<person>/...`) in which unchanged files are **hard links** to the
  previous version's copy (as rsync's `--link-dest`, in Transom's own Rust):
  a version costs only what changed.
- **Thinning** (oldest first): every version from the last day
  (`backup_hourly_for = 1d`), then one a day for a month
  (`backup_daily_for = 30d`), then one a week for as long as there is room.
- **Owners and permissions are kept**, so each person sees only their own
  files when restoring, and the drive is useless to another account.
- **Not copied**: caches (`.cache`, Flatpak apps' caches), the trash, and
  the Windows system folders inside bottles' layers (`drive_c/windows`,
  rebuilt from the system); everything else in each home folder is,
  bottle layers (game saves) included.

**The backup drive is never visible to bottles or people**: transom-volumes
gives it no drive letter (it is known by its filesystem's UUID in
`[security] backup_drive`), and it is mounted only while a backup or a
restore runs, at a folder only root can enter (`/run/transom/guard`),
outside every bottle's view. Ransomware in a bottle can't reach it even
while it is plugged in.

**Setting it up**: Settings, Security, *Choose a backup drive*: the USB
drives plugged in are listed. File history needs a Linux filesystem (hard
links): a drive with FAT, exFAT or NTFS is **formatted as ext4 after
asking clearly** ("Everything on it will be erased"), with an
administrator's approval. Formatting offers **encryption** (LUKS2, as the
installer's data disk): the computer keeps its own key for it
(`/config/security/backup.key`, root's only) so hourly copies need
nothing typed, and the person sets a passphrase to open it on another
computer. **Encryption is offered but off by default**: File history is
first of all for getting files back after a failure or ransomware, often
on a new computer, where a forgotten passphrase would lose everything;
a drive carried around with a laptop should have it on (the setup says
so).

**Restoring**: File Explorer's right-click on a file or folder, *Previous
versions* (the versions of it on the backup drive, newest first; *Restore*
puts one back in place, *Restore to...* beside it as "Name (5 Dec 2026
14.00)"), and Settings, Security, *Restore a folder* (a whole folder from
a version). transom-guard does the copying, as root, only from the
asking person's own files in the backup, back with their owner.

**Notices**: a notification when no backup has been made for 7 days
(`backup_warn_after`) though a backup drive is chosen ("Plug in your
backup drive"); one when the drive is full.

- **Unplugged mid-copy**: the copy stops, the unfinished version (named
  `.partial`) is removed at the next backup, which starts again; finished
  versions are never touched.
- **A full drive**: the oldest versions go first (never the newest
  finished one), then, if a backup still doesn't fit, it stops and says so.

**Quirks and limits**

- **Only the people's folders** (`C:\Users`, everyone's) are copied: not
  other drives, not Transom's settings (`/config`), not installed programs.
- **A changed file is copied whole** each time (no partial copies of big
  files): a 4 GB file changed every hour costs 4 GB an hour until thinned.
- **A backup starts within seconds of the drive being plugged in** when
  one is due, and runs while you work; a backup or restore asked for
  while one runs waits for it.
- **Restore overwrites the file in place** (the version there now is gone
  unless File history has it); *Restore beside it* keeps both.
- **An encrypted backup drive opens on another computer** with its
  passphrase on any Linux (LUKS2; `cryptsetup open`); Windows can't read
  it (nor an unencrypted one: ext4) without extra software.
- **A file can be linked into at most about 65,000 versions** (ext4's
  limit); past that it is copied again.
- **Thinning counts days and weeks in UTC.**
- **A drive chosen but never used** gets its first reminder
  `backup_warn_after` after Transom started with it chosen (a restart
  counts again from then).
- **The drive is erased when chosen**: what was on it is gone, even if it
  was already ext4.

## 5. Dangerous sites in Jalousie

Beside the shield (J5, `browser.md`), Jalousie checks **each page it goes
to** (the address in the bar, links, redirects; not every image and
script, which the shield's lists handle) against lists of phishing and
malware sites **kept on this computer**. A listed site gets a warning page
instead: what list named it, **Go back** (the main button), and a small
*Continue anyway* (for this site, until Jalousie is closed). Nothing about
browsing is sent anywhere: the lists are downloaded whole.

Lists (domains; a site and every name under it; `licences.md`):

- **Phishing Army** (`phishing.army`, phishing domains, refreshed every 3
  hours): its licence page says it "does not impose an additional
  restriction on access to or use of its generated feeds by individuals,
  organizations or commercial services".
- **HaGeZi's Threat Intelligence Feeds** (medium: malware, phishing, scam
  and command-and-control domains, refreshed daily): GPL-3.0.
- **URLhaus** (abuse.ch, malware download sites): only with an abuse.ch
  Auth-Key (below).

OpenPhish's community feed was left out: its terms forbid automated and
"customer protection" use without consent. Phishing.Database (MIT) has
had no update since October 2026 and its mirror was down.

## Lists: what is downloaded, and from where

A sandboxed service, **security-lists** (`transom security update-lists`,
run as its own account `seclists`, Landlock and the strict system-call
filter, changing only `/config/security/lists`), downloads the lists on a
schedule (`[security] lists_every = 12h`) and writes them in the forms
Transom reads (the known-bad hashes as one sorted file; the site lists as
one sorted file of names). Only on computers with the desktop
(`[security] lists = auto`): a server, such as the StepHub appliance,
downloads nothing unless set to `yes`.

| What | From | When | Sent |
|---|---|---|---|
| Phishing Army's domains | `https://phishing.army/download/phishing_army_blocklist.txt` | every `lists_every` | a plain download (curl's User-Agent) |
| HaGeZi's TIF (medium) | `https://cdn.jsdelivr.net/gh/hagezi/dns-blocklists@latest/wildcard/tif.medium-onlydomains.txt` | every `lists_every` | a plain download |
| MalwareBazaar's recent SHA-256 hashes, URLhaus | `mb-api.abuse.ch`, `urlhaus-api.abuse.ch` (`/v2/files/exports/KEY/...`) | every `lists_every`, **only with `abuse_ch_key` set** | the key in the address |

Nothing about the person, their files, their programs or the pages they
visit is ever sent. A program's hash is looked up on this computer only.
`[security] lists = no` turns every download off (the checks then use
whatever lists are already there, and the Security page says how old they
are).

**The known-bad hash list needs an abuse.ch key.** Since 21 October 2026
abuse.ch gives its file exports (MalwareBazaar's hashes, URLhaus) only to
signed-in users with a free Auth-Key, for not-for-profit use, with volume
limits ("Authenticated Users may access the Platforms for not-for-profit
purposes, subject to usage limitations", https://abuse.ch/terms-of-use/);
the old open URLs answer "410 Gone". One key built into Transom would put
every computer's downloads on one account, against those terms. So
**without a key, Transom has no known-bad hash list**: an administrator
who wants one gets a free key at https://auth.abuse.ch/ and sets
`[security] abuse_ch_key` (Settings, Security). Until then the first-run
check is the signature alone, and the Security page says so. No other
free list of harmful programs' hashes was found that may be downloaded
this way.

**Quirks and limits**

- **Nothing is downloaded in the first ten minutes after start-up.**
- **MalwareBazaar's export has only the last two days' hashes**: the list
  grows with each download (up to 4 million hashes, 128 MB), so a computer
  that was off for a while misses what was added meanwhile.
- **On the live disc without a data disk** the lists are kept in memory
  and gone at shutdown.
- **A list that can't be downloaded** keeps what it had; the Security
  page shows each list's age.

## 6. The Security page and `transom security`

Settings' **Security** page (`transom-settings security`; and `transom
security` in Terminal) shows:

- **The first-run check**: on or off, the trust store's size, and each
  list with its age and size ("Known harmful programs: no list (needs an
  abuse.ch key)", "Dangerous sites: 2 lists, 250,000 sites, 3 hours old").
- **Programs in trial mode** (the person's portable ones and installed
  ones), each with *Trust* (an administrator's approval for installed
  ones); and programs refused as known harmful, with *Allow*
  (administrator).
- **The tripwire's recent events** (when, which program, how many files,
  what was chosen), and the programs always allowed, with *Watch again*.
- **File history**: the backup drive, the last backup and its size, the
  next, *Back up now*, *Choose a backup drive*, *Restore a folder*.
- **Jalousie's lists**: their ages (the same lists as above).

Its settings are `[security]` in `system.ini`, on the same page (Apply asks
for an administrator, as every system setting).

| Setting | Default | Meaning |
|---|---|---|
| `check_programs` | `yes` | The first-run check and trial mode. `no`: every program runs with its usual permissions, as before R12. |
| `signed_programs` | `normal` | `normal`: validly signed programs run normally. `listed`: only `trusted_publishers`' do. |
| `trusted_publishers` | (none) | Names or `sha256:` fingerprints (above). |
| `trial_network` | `yes` | The network in trial mode. |
| `tripwire` | `yes` | The ransomware tripwire. |
| `tripwire_files`, `tripwire_seconds` | `30`, `20s` | How many existing files changed in how long trips it. |
| `backup_drive` | (none) | The backup drive's filesystem UUID (set by *Choose a backup drive*). |
| `backup_every` | `1h` | How often File history copies while the drive is plugged in. |
| `backup_hourly_for`, `backup_daily_for` | `1d`, `30d` | Thinning: every version, then daily, then weekly. |
| `backup_warn_after` | `7d` | A notice when no backup has been made for this long. |
| `lists` | `auto` | Downloading the lists: `auto` (with the desktop), `yes`, `no`. |
| `lists_every` | `12h` | How often. |
| `abuse_ch_key` | (none) | An abuse.ch Auth-Key, for MalwareBazaar's hashes and URLhaus. |
| `browser_lists` | `yes` | Jalousie's dangerous-site warnings. |

## 7. No bundled virus scanner

Transom doesn't ship a virus scanner, by the maintainer's decision: a
scanner reads every file it is shown, which costs time and battery (on the
older computers Transom is for, a lot), and is itself a large program
parsing untrusted files as root, a common target. The layers above
contain what a scanner is mostly there to catch. Someone who wants one can
add **ClamTk** (a window for ClamAV) from Flathub through Software
(`flatpak.md`): it scans folders on request with ClamAV's signatures and
updates them itself. It runs as the person, with Flatpak's sandbox, and
sees what they let it see; Transom doesn't run it in the background.

## The StepHub appliance

StepHub is a native server role (`roles.md`), not a bottle: the first-run
check, trial mode and the tripwire don't touch it (its service runs under
its own account in the `servers` group, not in a session's `bottle-*`
cgroup). The appliance (`images.md`) has no desktop, so with `lists = auto` it
downloads no lists, and transom-guard is switched off in it: there are no
people's folders to watch.

## Testing

- **Unit tests** (`transom-trust`): signatures made by the tests' own code
  (a test root, an intermediate CA, a publisher, a time-stamping root and
  service, all made on the spot with ECDSA keys): valid, unsigned,
  changed after signing, data after the signature, an untrusted root (and
  the same allowed by a listed fingerprint), an expired certificate with
  and without a time stamp, a time stamp from an untrusted root, the wrong
  key usage, and the policy (normal, trial, refused, allowed, listed).
- **The VM's test signatures**: `transom-testsign` (in
  `transom-testclients`) signs the Windows test programs with a test root
  made when the test disk is built; the test disk's settings trust that
  root through `trusted_publishers`. The real trust store is never given
  test certificates; the owner's signing keys are never used.
- **VM tests**: `security-firstrun` (signed, unsigned, tampered and
  known-bad test programs: normal, trial, trial and refused; an
  administrator's override), `security-trial` (a trial program can't see
  Documents or other drives; trusted, it can), `security-tripwire` (a
  harmless Windows test program renames and rewrites files in a test
  folder it makes in Documents: frozen, the prompt, *Stop it*),
  `security-backup` (a test USB disk: set up, backed up, a file changed,
  backed up again, a previous version restored, unplugged mid-copy),
  `jalousie-dangerous` (a listed test site warned about, *Go back*,
  *Continue anyway*).

## Waiting on the maintainer

- **The known-bad hash list needs an abuse.ch Auth-Key** (above). Transom
  ships without one (default: no hash list); should the maintainer want
  one for their own computers, it goes in `[security] abuse_ch_key`.
  Whether to look for another hash source is open.
- **Encryption of the backup drive is off by default** (reasons above);
  the maintainer may prefer it on.
- **Thresholds** (30 files in 20 seconds) are a first choice, to be tuned
  after real use.
