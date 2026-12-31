# Accounts and passwords

Each person who uses the computer can have an account, with their own files,
settings and saved passwords. Accounts live on this computer only: there's no
online account.

**Settings**, **Accounts** has everything in this chapter except where it says
otherwise.

## Kinds of account

| Type | For |
|---|---|
| **Administrator** | Someone who looks after the computer. Approves changes with their own password. |
| **Standard** | Someone who uses it. Changes to the system need an administrator's name and password. |
| **Limited** | Someone who should use only what's installed: a child, a shop counter, a shared office PC. |

The first account is an administrator. There must always be one.

## Add, change or remove an account

Fill in **Add an account** with a name, a password of at least 8 characters and
a type, then press **Add account**.

A new type applies the next time that person signs in. Removing an account keeps
its folder in `C:\Users`, so nothing is lost by mistake.

## Change your password

Press **Change password** beside your own name. Your saved browser passwords stay
as they are.

**Set a new password** for someone else only if they've forgotten theirs. Their
saved browser passwords can't be read after that, by anyone.

## If you forget your password

Use the **recovery key**, the 48 digits shown when Transom was installed:

1. At the sign-in screen, choose **Forgot password?**
2. Type your account's name, the recovery key, and a new password twice.

The same key works for every account on the computer, and keeps working. To get a
new one, open **Settings**, **System**, and press **Make a new recovery key**. The
old one then stops working.

**Without the key**, use the Transom USB stick. Start from it, open **Install
Transom**, and on the first screen choose **Reset a password on this computer…**
If the disk is encrypted, you also need its passphrase.

Either way, your saved browser passwords are lost.

This means anyone with a Transom stick and your computer can set a new password.
If that worries you, encrypt the disk when you install.

## The question before a change

When something would change the system, the screen dims and Transom asks whether
to allow it. The question names the change and the program that asked. An
administrator types their password. A standard or limited account needs an
administrator to type theirs.

No program can draw on that screen, read it or answer it. It asks every time: a
password given once doesn't cover the next change.

Nothing asks you when you switch off, restart, join Wi-Fi or change your own
settings.

## Limited accounts

A limited account can use Transom's own programs and what an administrator has
installed for everyone. Nothing else runs: not a download, not a program on a USB
stick, and not Terminal.

**USB drives, cards, discs and phones are blocked** until an administrator allows
them. File Explorer shows one as *needs an administrator*. Double-click it, and
choose:

- **Allow until it's unplugged**, for one use.
- **Always allow this drive**, for a drive you know. **Settings**, **Security**
  lists these, and takes them off again.

An administrator can install a program for a limited account from its own
desktop, by typing their name and password when asked.

To change these rules for every limited account, see the `[limited]` section of
[system.ini](settings-file.md).

## A guest account

Turn on **Guest** to let someone use the computer without an account. They choose
**Guest** on the sign-in screen, with no password. It's a limited account, and
everything in it is deleted when they sign out.

It's in **Settings**, **System**, or `[guest] enabled = yes` in
[system.ini](settings-file.md).

## One program only (a kiosk)

A kiosk starts straight into one program or web page, full screen, with no
taskbar and no way out to the desktop. If the program closes, it starts again.

1. Make a limited account for it.
2. In **Settings**, **System**, or the `[kiosk]` section of
   [system.ini](settings-file.md), set the account, and the program or web
   address.
3. Restart.

To get out, press **Ctrl+Alt+Del** and give an administrator's name and password.

## Start over

This removes every account, everyone's files, the programs and the settings, and
keeps Transom. Use it before you pass the computer on. **Copy off what you want to
keep first.**

Open **Settings**, **System**, and press **Start over…** It asks for the new first
account, then for an administrator, then restarts.

If nobody can sign in, choose **Transom: start over (remove everything)** in the
boot menu.

Files are deleted, not securely erased. If the disk held anything sensitive and
wasn't encrypted, someone with the right tools could recover some of it.

## Who changed what

Every request to change the system is written down, with who asked, who approved
it and what happened. So is every sign-in. Read it in Terminal with
`transom log authd`. Passwords are never in it, and anyone on the computer can
read it.

## Commands

| Command | What it does |
|---|---|
| `transom password` | changes your password |
| `transom admin account add NAME --name "Full Name"` | adds a standard account (`--admin` or `--limited` for another type) |
| `transom admin account remove NAME` | removes one, and keeps its folder |
| `transom admin account role NAME standard` | changes its type |
| `transom admin account password NAME` | sets a forgotten password |
| `transom admin recovery-key` | makes a new recovery key |
| `transom admin drive allow E --always` | allows a drive for limited accounts |
| `transom admin shell` | opens a Terminal that can change anything. Type `exit` when you're done: what you started in it ends too. |

## Limits

- **After five wrong passwords in a minute**, that account waits until the minute
  is up.
- **In Terminal, over SSH or on a text screen**, the question before a change shows
  as text in the same window, where another program of yours could imitate it.
- **You can't remove the account you're using**, or the last administrator.
- **Signing out ends every program you have running**, including any left in the
  background.
- **Steam, Heroic and other launchers can't run games for a limited account.** The
  games are in the person's own folder, where nothing runs.
- **A limited account can still run scripts inside an installed program**, such as
  a spreadsheet's macros.
- **A limited account can't sign in on a computer without a desktop.**
- **A kiosk uses one screen.** Others show the wallpaper. A second window of the
  same program shows full screen too.
- **If `accounts.ini` is edited by hand and has a mistake in it, nobody can sign
  in.** Use Settings or the commands above instead.
- **Starting over can't remove an encrypted computer's files** without the
  passphrase. Install again from the USB stick.
