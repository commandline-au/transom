# The desktop

The desktop works much as Windows 11's does: a taskbar along the bottom, a start
menu, windows you snap to the sides, and most of the shortcuts you know. This
chapter covers what's there and what's different.

Settings named here are yours alone. Other people on the computer have their own.

## Sign in, lock and sign out

Type your password and press **Enter**. If there are several accounts, pick yours
at the bottom left first. The two round buttons at the bottom right restart the
computer and shut it down. When you've started from the Transom USB stick, the
desktop opens by itself, with no password.

- **Lock**: press **Windows+L**. Press a key or click to type your password.
- **Sign out**: open the start menu, press the power button and choose **Sign
  out**. Every program you started is closed, so save your work first.
- **Restart** and **Shut down** are in the same menu.

Forgotten your password? See [Accounts and passwords](accounts.md).

## The taskbar

| Click | What happens |
|---|---|
| An app that isn't open | It starts |
| An app with one window | The window comes to the front, or is minimised if it's already there |
| An app with several windows | The next one comes to the front |
| Right-click an app | Open another copy, pin or unpin it, or close its windows |
| Drag a pinned app | It moves along the taskbar, among the pinned ones |
| The network, sound or battery icons | Quick settings |
| The clock or the bell | Notifications and the calendar |
| The thin strip at the far right | Shows the desktop; click it again to bring the windows back |

A line under an app means it's open, and a longer, coloured line marks the one
in front. **An amber button** means the app wants your attention: for example, a
link opened in the browser behind your other windows.

Other programs' icons sit at the right, in the tray. Click one for the program's
own action, or right-click it for its menu. Some programs, such as Steam, close
to the tray and keep running there: quit them from that menu. Transom adds two
icons of its own when they're needed:

- **Eject**, while a USB drive, memory card or phone is open. Choose the drive,
  and wait for the message that it's safe to remove.
- **Restart to finish updating**, when an update is waiting. See
  [Updates](updates.md).

## The start menu

Press the **Windows key** and start typing. The search finds apps, and the files
and folders in your own folder by name. The last line, **Run**, runs what you
typed as a command. Use the arrow keys and **Enter** to choose.

**Pinned** shows up to 18 apps. **All apps** lists everything from A to Z.
Right-click an app anywhere in the menu to pin it to Start or the taskbar. For a
Windows program you can also choose **Uninstall…** there, and on a laptop with
two graphics chips, **Open on the discrete GPU**.

**Windows+R** opens **Run**, which takes a program, a folder or a file, such as
`D:\Photos`.

## Quick settings

Press **Windows+A**, or click the network, sound or battery icons. What you see
depends on your computer:

- **Wi-Fi**, **Bluetooth**, **VPN** and **Flight mode**. The arrow on a tile
  lists the networks or devices.
- **Dark mode**, **Taskbar at left**, **Clear taskbar** and **Night light**.
- **Colours**, the colour schemes.
- **Tap to click**, **Reverse scrolling** and **Pad off with mouse**, for a
  touchpad.
- Screen brightness, volume (click the speaker to mute), and **Power mode**.
- **Lock**, **Sign out** and **All settings**.

Wi-Fi and VPN are in [Network](network.md). Bluetooth, sound and power are in
[Devices](devices.md).

## Notifications

A notification shows at the bottom right for a few seconds, then waits behind the
bell until you dismiss it. A dot on the bell means there are new ones. Click a
notification to do what it offers, such as opening a download.

## Move and arrange windows

- **Snap**: drag a window by its title bar to the left or right edge for half the
  screen, to a corner for a quarter, or to the top to maximise it. A shaded area
  shows where it will go. Drag it away to get its old size back.
- **Maximise or restore**: double-click the title bar.
- **Resize**: drag an edge or a corner.
- **Switch**: hold **Alt** and press **Tab**. **Windows+Tab** shows every window
  at once, and you click the one you want. Both work over a full-screen game.

A program can't push itself in front of the one you're using. Its taskbar button
turns amber instead.

## Keyboard shortcuts

| Keys | What they do |
|---|---|
| Windows, or Windows+S | Start menu, ready to search |
| Windows+R | Run |
| Windows+E | File Explorer |
| Windows+I | Settings |
| Windows+A | Quick settings |
| Windows+N | Notifications and the calendar |
| Windows+D | Minimise every window; again to bring them back |
| Windows+L | Lock |
| Windows+V | Clipboard history |
| Windows+. or Windows+; | Emoji |
| Windows+Left, Windows+Right | Snap to the left or right half |
| Windows+Up | Maximise |
| Windows+Down | Restore a maximised or snapped window; otherwise minimise it |
| Alt+Tab, Alt+Shift+Tab | Switch windows |
| Windows+Tab | Task view |
| Alt+F4 | Close the window |
| Print Screen | Screenshot of every screen |
| Windows+Shift+S | Snip part of the screen |
| Ctrl+Shift+Esc | Task Manager |
| Ctrl+Alt+F2 | A text screen with its own sign-in, if the desktop won't respond. **Ctrl+Alt+F1** comes back. |
| Ctrl+Alt+Backspace | End your session at once. **Programs aren't asked to save.** |

The keys for the Magnifier, the screen reader and other help are in
[Accessibility](accessibility.md). The keyboard's volume and brightness keys work
too.

## Change how it looks

Open **Settings**, **Personalise**, or right-click the desktop and choose
**Personalise**. Changes show at once.

- **Colours**: Sienna, Raspberry, Mint, Navy, Lemon, Indigo and Morello. Each
  sets the accent colour and the glow of the background. Transom's own icons
  follow.
- **Dark mode**: on to begin with.
- **Taskbar**: at the left instead of centred, or clear, so that the background
  shows through.
- **Background**: **Choose a picture ...** (PNG or JPEG), **Slideshow from a
  folder ...**, or **Transom's own**. A slideshow changes every 5 minutes to every
  day, as you choose.

In File Explorer you can also right-click a picture and choose **Set as desktop
background**, or a folder and choose **Use for desktop slideshow**.

For an accent colour of your own, set `accent = #rrggbb` under `[desktop]` in
`C:\Users\NAME\Settings\desktop.ini`. The background's glow keeps the scheme's
colours.

## Night light

Night light makes every screen warmer, which is gentler on the eyes in the
evening. The quick settings tile turns it on and off. **Settings**, **Display**
has the rest:

- **Schedule**: **Off**, **On now**, **Sunset to sunrise** or **Set hours**.
  Sunset is worked out for the main city of your time zone, so Transom doesn't ask
  where you are.
- **Strength**: 0% changes nothing, and 100% is as warm as it goes.

## Several screens, and their size

Plug in a screen and the desktop spreads to it. To arrange your screens, open
**Settings**, **Display**:

1. Drag each screen to where it stands on your desk.
2. Click one to choose its **Resolution and refresh rate** and its **Scale**, which
   makes everything on it bigger or smaller. Transom suggests a scale to begin
   with.
3. Press **Make this my main display** for the one that should have the taskbar.
4. Press **Apply**.

If a new resolution doesn't show properly, wait: the old one comes back after 15
seconds unless you press **Keep changes**.

When you unplug a screen, its windows move to the others after about 5 seconds.
A screen that drops out for a moment, as many do when they wake, keeps its
windows.

## Widgets

Widgets sit on the desktop, over the background. Right-click the desktop and
choose **Add widgets…**, then pick one:

| Widget | What it shows |
|---|---|
| **Clock** | The time with hands or digits, the date, the next alarm, and up to three other cities |
| **Weather** | Now and the next few days, for a place you choose |
| **Sonos** | What a Sonos room is playing, with play, skip and volume |
| **System monitor** | Processor, memory, graphics and network |
| **Sticky note** | Your own text, in one of six colours |

Drag a widget to move it. Right-click it for **Settings…** and **Remove**. The
settings have its size, how see-through it is, **Borderless**, and **Shadow under
text**, which keeps it readable over a picture. A click on most widgets opens the
app they belong to, or the forecast's page for Weather.

**Weather** comes from the Norwegian Meteorological Institute. Only the place's
coordinates, to about a kilometre, are sent. It starts with your time zone's
city. Degrees are Celsius, or Fahrenheit if your region is the United States.

**A sticky note** is a text file in `Documents\Sticky notes`, saved as you type.
The **•** button starts a list line. Removing the widget keeps the file.

## Clipboard history and emoji

**Windows+V** shows what you copied lately, text and pictures. It's off until you
press **Turn on**, so that a copied password isn't kept without your say. Click an
item to paste it. Pin one to keep it after you sign out. **Clear all** removes the
rest, and **Turn off** forgets everything that isn't pinned.

The last 25 copies are kept, until you sign out. Anything a password manager
marks as secret isn't kept, nor is a copy over 1 MB of text or 8 MB of picture.

**Windows+.** opens the emoji. Type a word such as *heart*, or look through the
groups, and click one to put it where you were typing.

## Take a screenshot

**Print Screen** takes every screen as one picture. It's copied, ready to paste,
and saved in `Pictures\Screenshots`.

For part of the screen, press **Windows+Shift+S**, or open **Snipping Tool** from
the start menu. The screen freezes and a bar appears:

1. Choose **Rectangle**, **Window** or **Full screen**.
2. Drag over the area, or click the window or screen.

**Esc** or a right-click cancels. The bar also has:

- **Pointer** and **Taskbar**: whether each is in the picture. Both choices are
  remembered, and count for Print Screen too.
- **Delay ▾**: 3, 5 or 10 seconds. Use it to catch an open menu. The screen comes
  back to life, you open the menu, and it freezes again when the countdown ends.

**Click the notification to mark the picture up.** You can add arrows, rectangles,
highlighter, text and pen, then **Copy** or **Save**. **Blur** and **Black out**
really replace what's under them, so it can't be recovered. But the picture as
you took it stays in its file until you save over it.

## Share your screen

When an app or web page wants your screen, for a video call or a recording,
Transom asks first. Choose a screen or a window and press **Share**, or press
**Esc** to refuse. It asks every time.

While you're sharing, what's shared has a yellow border, and the taskbar shows a
yellow **Sharing** sign. Press **Stop** there to end it, whatever the app does.
The others in the call never see your lock screen or a password question: the
picture turns black while one shows.

## Touchscreens

| Touch | What it does |
|---|---|
| Tap | Click |
| Press and drag | Drag: selects text, moves windows |
| Hold still, then lift | Right-click |
| Two fingers moving together | Scroll |
| Two fingers apart or together | Zoom |

## Dates, times and numbers

They follow your time zone's country. To choose another, open **Settings**,
**System**, **Region**. The change shows from your next sign-in, in Transom and
in Windows programs.

| Region | Date | Time | Number |
|---|---|---|---|
| Australia, New Zealand | 04/12/2026 | 3:42 pm | 1,234,567.5 |
| United Kingdom, Ireland | 04/12/2026 | 15:42 | 1,234,567.5 |
| United States | 12/4/2026 | 3:42 PM | 1,234,567.5 |
| Canada | 2026-12-04 | 3:42 p.m. | 1,234,567.5 |
| South Africa | 2026/12/04 | 15:42 | 1 234 567,5 |
| India | 04-12-2026 | 15:42 | 12,34,567.5 |

In any other country, the region starts as Australia.

## Tips

The first time you meet something that differs from Windows, a short tip explains
it. Press **Got it**, or **Turn tips off** for all of them. The **Tips** switch in
**Settings**, **Personalise** turns them back on, and shows every one again.

## When Transom asks for a password

Before a change to the system, the screen dims and Transom asks. Read the
question: it says what will change and which program asked. If you didn't expect
it, choose **No**. No program can draw on that screen or see what you type.

The heading is *Confirm it's you* when nothing will change and only your password
is checked, for example before Jalousie shows a saved password. See [Accounts and
passwords](accounts.md).

## Commands

| Command | What it does |
|---|---|
| `transom-open THING` | opens a file, folder or web address, as a double-click would |
| `transom-notify "Title" "Text"` | shows a notification, for scripts |
| `transom-pick open` | shows the Open dialog and prints the path you chose (`save` for Save as) |
| `transom displays` | lists your screens |

## Limits

- **There are no desktop icons.** Files you save to the Desktop are in its folder
  in File Explorer.
- **The taskbar is on the main screen only**, and stays at the bottom. The other
  screens show the background.
- **Nothing pops up over a taskbar button**: no window previews, and no list of an
  app's windows. Click again for the next one.
- **There's one desktop.** Virtual desktops aren't there, nor is the snap layouts
  menu on the maximise button, nor the offer of other windows for the free half.
- **Windows shortcuts that aren't in the table do nothing**, such as Windows+1,
  Windows+P, Windows+X and Windows+Z.
- **Alt+Print Screen and Windows+Print Screen don't take a screenshot.** Use
  Print Screen, or Windows+Shift+S for one window.
- **The start menu doesn't search Settings' pages, the contents of files or your
  other drives.** It looks a minute after you sign in, then when the menu opens if
  half an hour has passed, so a new file may not be found at once. Hidden files
  are left out.
- **The power menu has no Sleep.** Use the power button or close the lid: see
  [Devices](devices.md).
- **Transom is in English only.** Keyboards for other languages work.
- **A held key repeats at a fixed speed.** There's no setting for it.
- **Accounts have no pictures, and there's no PIN** or fingerprint sign-in.
- **The sign-in and lock screens are always dark**, and the sign-in screen keeps
  Transom's orange.
- **Other programs' icons don't follow the colour scheme.** Buttons use a lighter
  or darker shade of your accent, so that they stay readable.
- **Background pictures always fill the screen**, cropped to fit. A slideshow goes
  in name order, and notices new pictures at your next sign-in. A very large
  picture takes a moment to show.
- **The clear taskbar doesn't blur** what's behind it.
- **Title bars**: Windows programs show their icon there, and Transom's own don't.
  Some Linux apps draw a title bar of their own. Only the top corners of a window
  are round.
- **An app Transom can't match to a window** shows a plain icon on the taskbar.
- **Tray menus show their first level only.** Submenus don't open.
- **The busy pointer** can go on for some seconds after a program that opens no
  window of its own. It doesn't show for programs started from Terminal.
- **Notifications are forgotten when you sign out.** The bell keeps the last 50.
- **Night light doesn't show in screenshots or shared screens**, and changes
  without a fade. Some docks and virtual machines can't do it.
- **The pointer stays its normal size below 200% scale.** Make it bigger in
  [Accessibility](accessibility.md).
- **Windows programs use the main screen's scale**, on a second screen too, and a
  change of it shows the next time they start. Games draw at their own size.
- **HDR isn't supported.**
- **Two screens that don't say who they are**, swapped on one socket within 5
  seconds, are taken for the same screen.
- **Widgets pause while any window is maximised or full screen**, on any screen.
- **With a sticky note on the desktop, clicking the bare desktop** takes the
  keyboard from the window you were in.
- **Sticky notes hold plain text only**: no bold, pictures or tick boxes. If you
  edit the file in Notepad, the note shows it at your next sign-in.
- **The weather needs the internet.** Without it, the last forecast stays, with
  its time.
- **System monitor shows graphics use for AMD cards only.**
- **The Sonos widget can't choose music.** Use Speakers: see [The built-in
  apps](built-in-apps.md).
- **Clipboard items and emoji are pasted with Ctrl+V.** A program that pastes with
  other keys may not take them.
- **An emoji goes through the clipboard.** What you had copied is back a second
  later.
- **Emoji are in one colour**, with no skin tones, GIFs or symbols. The clipboard
  isn't shared with your other computers.
- **A screenshot leaves out a pointer that a program draws itself**, as games do.
- **Transom can't record the screen to a file.** An app such as OBS can.
- **The question before a share often says *An app***, because only apps from
  Software give their name. One screen or window can be shared at a time,
  minimised windows aren't offered, and a window's menus may be cut off at its
  edge. The app decides whether your pointer shows.
- **Web pages can share a whole screen, not one window. Windows programs can't
  share the screen at all**: use the web version, or the Linux app.
- **There's no on-screen keyboard, tablet mode or edge swipe**, and the screen
  doesn't turn with a tablet.
- **Pinching scrolls instead of zooming** in programs that zoom with the mouse
  wheel alone, such as some maps and games.
