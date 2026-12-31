# Files and drives

File Explorer works as you expect: folders down the left, files on the right,
drives under **This PC**. This chapter covers where things are, how USB and
Windows drives behave, and what File Explorer does differently.

## Where things are

| Place | What it is |
|---|---|
| `C:\Users\NAME` | Your own folder, shown as **Home**: Desktop, Documents, Downloads, Pictures, Music and Videos |
| `C:\Programs` | Windows programs installed for everyone |
| `C:\Config` | The computer's settings. You can look, but not change them here. |
| `D:`, `E:` and so on | USB drives, other disks, discs, phones and memory cards |
| `Z:`, `Y:` and so on | Network folders you've opened |

A drive keeps its letter: the same USB stick gets the same one each time you plug
it in.

Transom is Linux underneath, so each place has a Linux path too. `C:\Users` is
`/users`, and `D:\` is `/volumes/D`. You can type either kind in the address bar.

## Use File Explorer

Press **Windows+E**. Right-click a file, a folder or an empty space for what you
can do with it. The arrow beside a folder on the left opens it there, without
leaving the folder you're in.

| Keys | What they do |
|---|---|
| Enter | Open |
| F2 | Rename |
| Delete | Send to the Recycle Bin |
| Shift+Delete | Delete for good, after asking |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste |
| Ctrl+Shift+C | Copy as path |
| Ctrl+A | Select everything |
| Ctrl+Shift+N | New folder |
| Ctrl+N | New window |
| Backspace | Back |
| F5 | Refresh |

**Large icons** on the toolbar shows small previews of your pictures, and
**Details** goes back to the list. **Show hidden** shows files whose names start
with a dot, which is how Linux hides them. On some drives it also shows
`lost+found`, a folder the disk check uses. Leave that one alone.

**Terminal** on the toolbar opens Terminal in the folder you've selected, or in
the folder you're in if you haven't selected one. Right-clicking a folder offers
**Open in Terminal** too.

## Copy and move

Copy and paste, or drag. A label beside the pointer says what will happen. On the
same drive, dragging moves; to another drive, it copies. Hold **Ctrl** to copy or
**Shift** to move instead.

Each copy has its own window, with the speed and the time left. You can close File
Explorer and the copy carries on. Closing the copy's own window cancels it. The
computer won't go to sleep by itself while a copy runs. If some files can't be
copied, the rest still are, and you get a list at the end.

When files of the same name are already there, choose:

| Choice | What happens |
|---|---|
| **Replace them** | The files there are replaced |
| **Skip identical files** | Files with the same size and date are left. The rest are copied over the ones there. |
| **Keep both** | Yours go in beside them, as *name - Copy* |

Folders of the same name are merged. **If a copy was cut short, do it again and
choose Skip identical files**: it finishes the job. Take care, though: this isn't
Windows' *Skip*. It replaces any file that differs, even a newer one.

## The Recycle Bin

Deleted files go to the **Recycle Bin**, in the list on the left. Open it, select
a file and press **Restore** to put it back where it was. It never empties itself:
press **Empty Recycle Bin** when you need the room.

**Files on USB sticks and other drives don't go to the Recycle Bin.** They're
deleted for good, after a question that says so.

To get back an older version of a file, or one that's gone from the Recycle Bin,
you need File history: see [Staying safe](safety.md).

## See what's filling a drive

Right-click a drive or folder and choose **Show folder sizes**. It counts in a
window of its own. **Tree** lists the biggest folders first, and **Map** draws each
one as a box: click a box to go in, and **Up** to come back. Right-click anything
for **Send to Recycle Bin** once the count has finished.

**Show size on disk** counts the room files really take. Shortcuts count as
nothing, and folders you aren't allowed to open are marked *can't be read*.

## Open files

Double-click a file to open it.

| File | Opens in |
|---|---|
| Pictures: PNG, JPEG, GIF, BMP, WebP | Photos |
| Video and music | Media Player |
| Text, CSV, JSON, XML, scripts such as `.bat`, `.ps1` and `.py` | Notepad |
| PDF files and web pages | Jalousie |
| Zip files and other archives | File Explorer, as a folder |
| `.exe` and `.msi` | Runs, or installs: see [Windows programs](windows-programs.md) |
| Anything else | The app that handles it, once you've installed one |

If no app takes a file, File Explorer shows the folder it's in. Word and Excel
files, for example, open once you install LibreOffice from the Software app, or a
Windows program that registers them.

To use another program once, right-click the file and choose the **Open with** line
that names it.

## Zip files and other archives

Double-click a zip file to look inside it, and open or copy out what you need.
7z, RAR, tar and cabinet files work the same way.

- **Get everything out**: right-click it, choose **Extract all…**, and say where.
  If the archive has a password, you're asked for it. A file that's already there
  is kept, and the new one gets *(2)* after its name.
- **Make a zip**: select files or folders, right-click, and choose **Compress to
  ZIP file**.

**A file you open inside a zip is a copy.** Changes to it aren't saved back. Copy
it out first, then edit it.

## USB drives and memory cards

Plug it in, and it appears under **This PC**. FAT, exFAT and NTFS drives can be
read and written by everyone who uses the computer.

**Eject it before you pull it out.** Click the eject icon at the right of the
taskbar, or right-click the drive under **This PC** and choose **Eject**. The USB
port is switched off, so to use the drive again, unplug it and plug it back in.

**A USB drive in a Linux format shows as *not opened***, because a booby-trapped
one could attack the computer. Double-click it if you know where it came from. It
opens by itself from then on.

With a limited account, an administrator has to allow a drive first: see [Accounts
and passwords](accounts.md).

## If a drive is read-only

An NTFS drive that was pulled out while in use, or that Windows didn't close
properly, can be read but not changed. Transom tells you when you plug it in.

To repair it, click that notification, or right-click the drive under **This PC**
and choose **Check and repair…** An administrator approves it. Close any files
open on the drive first. It looks for problems without changing anything, then
offers **Repair**. A large drive takes a while.

**Copy off anything precious before you repair a drive with many problems.** The
NTFS repair is newer than Windows' own. If problems remain, run `chkdsk D: /f` on
a Windows computer.

`C:` is checked each time the computer starts. To ask for a full check,
right-click it and choose **Check and repair at next restart…**

## Disks inside the computer

When you add a disk inside the computer, it shows as **Local disk (E:), needs an
administrator**. Double-click it and have an administrator approve it. After that
it opens for everyone, every time. Disks that were already there when Transom was
installed are approved by themselves.

When you start from the Transom USB stick, the computer's own disks are read-only,
so trying Transom changes nothing. You can copy files off them to a USB drive.

## Drives locked by BitLocker

Many laptops sold with Windows encrypt their disk. Such a drive shows as *locked by
BitLocker*:

1. Double-click it under **This PC**.
2. Type its password, or its 48-digit recovery key. The key may be on a printout
   or a USB stick. If you used a Microsoft account with Windows, it's usually saved
   in that account, on Microsoft's website.

You can read the files and copy them off. **You can't change them**: use Windows
for that. The drive locks again when you eject it or restart.

## Phones and cameras

1. Plug the phone in and unlock it.
2. If it asks what to use USB for, choose **File transfer**.
3. Double-click the phone under **This PC**. Photos are usually in `DCIM`.

You do this each time you plug it in.

## Network folders

Type the folder's address in File Explorer's address bar, such as
`\\server\share`. If it needs a name and password, you're asked for them; a name
from a company network is written `DOMAIN\name`. The folder then shows as a drive,
for you alone, until you sign out. To close it sooner, right-click it and choose
**Disconnect**.

To share your own folders, see [Servers](servers.md).

## Commands

| Command | What it does |
|---|---|
| `transom drives` | lists the drives |
| `transom eject D` | ejects drive D: |
| `transom mount E` | opens a drive that's waiting |
| `transom unlock E` | unlocks a BitLocker drive |
| `transom admin drive check D` | looks for problems, and changes nothing |
| `transom admin drive repair D` | checks and repairs |
| `transom drives approved` | lists the approved internal disks |
| `transom admin drive letter D F` | makes drive D: drive F: from now on |
| `transom admin drive forget ID` | takes back a disk's approval |
| `transom net use H: //server/share --user 'DOMAIN\NAME'` | opens a network folder as H: |
| `transom net` | lists your network drives |
| `transom net use H: /delete` | disconnects one |

In Terminal, write a network folder with forward slashes, as above.

## Limits

- **There's no Undo in File Explorer**, so Ctrl+Z won't bring back a renamed or
  moved file.
- **You can't draw a box round files to select them**, or jump to a file by typing
  its name. Use Ctrl+click, Shift+click and the search box.
- **The search box looks in the folder shown only**, by name.
- **New windows open in Details with hidden files off.** Your last choice isn't
  remembered.
- **A drive's letter can be changed only in Terminal**, with the command above.
- **There's no preview pane**, and Properties is for reading only.
- **Pictures over 64 MB** show an icon instead of a preview.
- **Network computers aren't listed.** Type the address instead.
- **There's no setting for which app opens a kind of file.** Where Transom has an
  app for it, that one opens. **Open with** lists Notepad, up to six Windows
  programs and up to three other apps.
- **A file's kind comes from the end of its name**, not from what's inside. A
  picture with no `.jpg` won't open in Photos.
- **An Open or Save window takes one file at a time**, and can't make a new
  folder. Make the folder in File Explorer first.
- **You can't drag files to or from Windows programs or Jalousie.** Copy and paste
  instead, or use the program's own **Open** window.
- **While you drag between windows**, only the pointer shows, and Ctrl and Shift
  make no difference. Esc doesn't cancel: let go over the taskbar or a title bar.
- **The Recycle Bin takes files dragged from its own window only.** Nothing can be
  dropped on the desktop, or on `C:` itself, and drives can't be dragged.
- **A copy can't be paused**, and the files skipped aren't listed. The list of
  problems shows the first 500.
- **A folder isn't put in place of a file of the same name**, or the other way
  round. It's listed as a problem.
- **Moving a folder onto one of the same name** takes as long as copying it, even
  on one drive.
- **Copy and paste between File Explorer and other programs** passes the files'
  paths as text, not the files.
- **Files can't be added to a zip**, or renamed or deleted inside it. Make a new
  one.
- **Compress makes zip files only.** Archives packed with bzip2, such as
  `.tar.bz2`, don't open.
- **Dragging out of an archive stops at 64 MB.** Copy and paste, or use **Extract
  all…**
- **Links inside an archive are left out**, and so is anything that would land
  outside the folder you chose.
- **A large 7z or tar.gz takes a moment to open**, each time you start File
  Explorer.
- **In folder sizes**, a folder with more than 300 items lists the biggest 300.
  Another drive opened inside a folder isn't counted.
- **Windows' hidden partitions aren't shown**: recovery, reserved, and the PC
  maker's own.
- **Discs are read-only.**
- **A drive in a Linux format keeps its own permissions**, so a file on it may
  belong to somebody else.
- **The NTFS check can't finish what Windows left half done**, after fast start-up
  or hibernation. That may need Windows' chkdsk.
- **An internal disk that reports no serial number**, as in some virtual machines,
  is known by its formatting. Format it and it needs approving again.
- **Taking back a disk's approval** closes it once its open files are closed.
- **BitLocker drives that unlock with a chip, a smart card or a startup key** have
  no password. Use the recovery key.
- **iPhones aren't supported.** Send the photos another way, such as through a
  cloud service.
- **Plug in one phone at a time.** Some phones can't be told apart.
- **Phones are slower than USB sticks**, and a large folder takes a moment to
  list. On some, a file can't be changed in place: copy it, change it, and copy it
  back.
- **Network folders aren't remembered** when you sign out, apart from a company
  account's home drive, **H:**. That one needs the company's network.
- **From a limited account, no program runs** from a network folder.
