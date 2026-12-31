# When something goes wrong

Find what's happening below. If nothing here helps, the last section says how to
send us a useful report.

## Try these first

1. **Restart the computer.** Open the start menu, press the power button, and choose
   **Restart**.
2. **Look for a message.** The bell at the right of the taskbar keeps notifications
   you missed.
3. **Open Task Manager** (Ctrl+Shift+Esc) and see whether a program is using all the
   processor or memory.

## The computer won't start

| What happens | What to do |
|---|---|
| It stopped starting after an update | Wait. If a new version fails to start, Transom goes back to the old one by itself, after up to three tries: see [Updates](updates.md). |
| A black or garbled screen | Choose **Transom (basic graphics)** in the boot menu. If that works, the graphics driver is the problem: see [Devices](devices.md). |
| *Verification failed*, on blue | Secure Boot doesn't know Transom's key: see [Starting and installing](install.md). |
| It asks for a passphrase | The disk is encrypted. It's the passphrase from when Transom was installed, not your password. |
| *transom-boot crashed* or *transom-init crashed* | Take a photo of the screen, hold the power button to switch off, and report it. |
| It crashes or freezes at random | Run the memory test from the boot menu: see [Devices](devices.md). |
| Windows starts instead of Transom | Windows has put itself first. Choose Transom in the PC's boot menu: see [Starting and installing](install.md). |
| The stick or disc won't start | See [Starting and installing](install.md). |

## You can't sign in

- **Check Caps Lock** and the keyboard layout. The password box has an eye that shows
  what you've typed.
- **Wait a minute** after five wrong tries.
- **If the desktop itself doesn't respond**, press Ctrl+Alt+F2 for a text screen and
  sign in there. Ctrl+Alt+F1 goes back.
- **Choose Forgot password?** if you have the recovery key. Without it, use the
  Transom USB stick: see [Accounts](accounts.md).

## A program

| What happens | What to do |
|---|---|
| A Windows program doesn't start, or can't find your files | See *When a program doesn't work* in [Windows programs](windows-programs.md) |
| *A program was paused* | It changed many files quickly: see [Staying safe](safety.md) |
| *This program isn't installed* | Your account runs only installed programs. Ask an administrator to install it. |
| A game won't start | See *If a game won't start* in [Games](games.md) |
| A program is frozen | In Task Manager, choose it and press **End task** |
| A program vanished while a lot was open | The computer may have run out of memory. Transom then closes the program using the most, without a message, so that the computer doesn't freeze. Close other programs and browser tabs before you open it again. |
| A web page looks broken | Turn the shield off for that site: see [Jalousie](browser.md) |
| A site signs you out every time | Choose to keep it: see [Jalousie](browser.md) |

## A device

| What happens | What to do |
|---|---|
| No Wi-Fi networks | See [Network](network.md). If **Use manufacturer drivers** was off when you installed, most Wi-Fi won't work: see [Devices](devices.md). |
| No sound | Check the volume in quick settings (Windows+A). To choose another output, see [Devices](devices.md). |
| The desktop is slow | `transom gpus` in Terminal says whether the graphics card is drawing it |
| A printer isn't found | If it's on the network, add it by its address in **Settings**, **Printers**. If it's connected by USB, switch it off and on. Older ones need a driver, and don't work: see [Devices](devices.md). |
| A USB drive isn't there | See [Files and drives](files.md). On a limited account, an administrator must allow it. |
| The camera or microphone doesn't work in a call | See [Jalousie](browser.md) |

## You've lost a file

1. Look in the **Recycle Bin**.
2. If you've set up File history, right-click the folder it was in and choose
   **Previous versions…**: see [Staying safe](safety.md).
3. If a Windows program saved it, look in the folders listed under *Where programs
   keep your files* in [Windows programs](windows-programs.md).

## The disk is full

Empty the Recycle Bin. Then look at games and downloads, which are usually the
largest. Removing a program from the start menu removes its files too.

## Send us a report

1. Open **Settings**, **System**, and press **Make a problem report**. It writes a
   plain text file with your computer's hardware, Transom's version and recent
   messages.
2. **Read it before you send it.** It can contain your computer's name and the names
   of programs you use.
3. Go to **Report a problem** on the Transom website. Say what you did, what you
   expected and what happened. Paste in as much of the file as you're happy to share.

For a security problem, use the private route on that page instead.

## Look deeper

Transom's logs are plain text. In Terminal:

| Command | What it shows |
|---|---|
| `transom log transom-init` | starting up, and background services |
| `transom log authd` | sign-ins, and changes to the system |
| `transom log NAME 100` | the last 100 lines of any service's log |
| `transom service list` | background services, and whether they're running |
| `transom ps` | every process, and what started it |
| `transom drives` | the drives and their letters |
| `transom hardware-report` | everything about the computer, and any device without a driver |
| `transom update` | the version running, and whether an update is waiting |

## Limits

- **Logs from the live USB stick are lost** when you switch off.
- **If Transom can't start at all**, its logs can be read only from another Linux
  system, or after starting from the USB stick.
