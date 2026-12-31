# The desktop

Roadmap step 7; design 2.4, 3.3 and 6. What you see after signing in: the
taskbar and start menu, windows and how to arrange them, the secure prompt,
drive letters, and the core apps (File Explorer, Terminal, Notepad, Task
Manager, Software in `flatpak.md`, and Settings in `system-ini.md`).

## Signing in

| Situation | What happens |
|---|---|
| **Live disc** (no user accounts) | The desktop starts by itself as `live`. |
| **User accounts exist** | The screen shows the sign-in screen: pick an account (bottom left, when there are several), type its password, press Enter. Restart and Shut down are at the bottom right. |
| **No graphics device**, or `[roles.desktop] enabled = no` | Text sign-in on every console. |

The desktop runs on the first console (tty1, `[roles.desktop] console`).
Ctrl+Alt+F2 switches to a text console with its own sign-in, for
administration when the desktop can't be used; Ctrl+Alt+F1 goes back to
the desktop. F3 to F6 show empty consoles (until the third update, F2 did
too).

**Signing out** (start menu, power button, Sign out) closes every window
and ends every program you started, then shows the sign-in screen again.

**Locking** (Windows+L, or Lock in the power menu): the lock screen shows
the time; press a key or click to type your password. The live account
unlocks with a click on Unlock, or Enter.

## The taskbar

From the left (or centred, the default): **Start**, **Search**, your
**pinned apps** and the **apps that are open**. A line under an app shows
it has windows open; a longer, coloured line marks the one in front.
An app whose window **wants attention** turns amber, with an amber line
(R12 engine work): a window that isn't in front and asked for it, which
doesn't come forward by itself. Jalousie asks when an address from another
program (a PDF double-clicked in File Explorer) opens in it out of sight;
Windows programs ask with FlashWindow (Wine passes it on), other X11
programs with the urgency hint, Wayland programs by asking to be activated
without a fresh click or key of yours. Activating the window (its button,
Alt+Tab, a click on it) clears it. Windows flashes such a button a few
times first; Transom's stays steady.
At the right: other programs' **tray icons**, the **network** (and
**battery**, on laptops) status, the **clock** and date, the
**notifications** bell, and a thin strip that **shows the desktop**.

| Click | Does |
|---|---|
| An app with no window | Starts it. |
| An app with one window | Brings it forward; if it is already in front, minimises it. |
| An app with several windows | Brings the next one forward. |
| Right-click an app | Start another copy, pin or unpin it, close its windows. |
| Drag a pinned app | Moves it along the taskbar (among the pinned apps). |
| The network or battery icon | Quick settings: dark mode, taskbar position, Lock, Sign out. |
| The clock or the bell | Notifications and the calendar. |
| A tray icon | The program's own action; right-click for its menu. |
| The eject icon (a USB drive, phone or memory card open; R15) | A menu of the drives: choose one to eject it, as File Explorer's Eject; a notification says when it can be removed (or what still uses it). The icon goes with the last drive. |
| The update icon (an update installed in the background; R15) | *Restart now to finish updating*, or *Later*: the update starts at the next restart either way. |
| Right-click the desktop | *Display settings* (screens: placement, scale, the main one), *Personalise*, *Open in Terminal*. |

## The start menu

Press the **Windows key** (alone) or click Start. Start typing to search:
apps by name and keywords, files and folders in your user folder by name,
and as a last line, **Run** what you typed as a command. Arrow keys move
through the results; Enter opens the selected one.

**Pinned** shows up to 18 apps, six to a row in the middle of the menu
(from the eighth update; they started at its left edge before); **All apps** lists every installed app A
to Z. Right-click an app there, in All apps or in the search results to
pin it to Start or the taskbar, or unpin it (until the fourth update only
the pinned tiles had that menu, so an app could be pinned to Start only
by editing `start_pinned` in desktop.ini). Your name and the power button (Lock,
Sign out, Restart, Shut down) are at the bottom.

**Windows+R** opens **Run**: type a program, a folder or a file (with a
drive letter, such as `D:\Photos`, or a real path), and press Enter.

## Keyboard shortcuts

| Keys | Does |
|---|---|
| Windows | Start menu |
| Windows+S | Start menu, to search |
| Windows+R | Run |
| Windows+E | File Explorer |
| Windows+I | Settings |
| Windows+D | Minimise every window; again to bring them back |
| Windows+L | Lock |
| Windows+A | Quick settings |
| Windows+N | Notifications and calendar |
| Windows+V | Clipboard history (R15; off until turned on in it) |
| Windows+. or Windows+; | The emoji panel (R15) |
| Windows+Left / Right | Snap the window to the left or right half |
| Windows+Up | Maximise |
| Windows+Down | Restore a maximised or snapped window; minimise one that is neither |
| Alt+Tab, Alt+Shift+Tab | Switch windows (most recent first); let go of Alt to switch |
| Windows+Tab | Task view: every window, click one |
| Alt+F4 | Close the window |
| Print Screen | A screenshot of every screen, saved in Pictures\Screenshots and copied (R12) |
| Windows+Shift+S | The snip view: a rectangle, a window or a whole screen, with a 3 or 5 second wait and the pointer on or off (R12) |
| Ctrl+Shift+Esc | Task Manager |
| Ctrl+Alt+F2 | A text console with its own sign-in; Ctrl+Alt+F1 for the desktop (F3 to F6 show empty consoles) |
| Ctrl+Alt+Backspace | End the desktop session at once (like signing out, without asking programs) |

Holding a key repeats it after half a second, 30 times a second, as on
Windows. There is no setting for this yet.

## Calculator

**Calculator** (R15, start menu) has Windows' two modes, chosen at its top
(or Alt+1 and Alt+2); the one last used comes back:

- **Standard** works each operator as it comes, as Windows' Standard does:
  2 + 3 × 4 = 20. Percent after + or − is that percentage of the number
  before (200 + 10% = 220); after × or ÷ it is the number over 100.
- **Scientific** follows precedence and brackets (2 + 3 × 4 = 14): sin,
  cos, tan and their inverses (degrees or radians: DEG/RAD), x², x³, xʸ,
  √x, ∛x, 10ˣ, eˣ, log, ln, n!, |x|, mod, π and e.

Test: `calculator`. Both have memory (MC, MR, M+, M−, MS), = again repeats the last operation
(2 + 3 = = gives 8), and the keyboard works as on Windows: digits, + − * /
^ %, Enter or =, Backspace, Delete (CE), Escape (C), ( and ); Ctrl+C copies
the result, Ctrl+V types a number in. Numbers are grouped as the region
writes them (1,234,567.5; 1 234 567,5 in South Africa).

Quirks and limits: numbers are double-precision floating point (about 16
significant digits; 0.1 + 0.2 shows 0.3 because the 16th digit is rounded
away), where Windows' Calculator keeps exact decimals; there is no
history list, Programmer, Date calculation or unit converter yet.

## Clock

**Clock** (R16, start menu; `transom-clock`) is Transom's Alarms & Clock,
with four pages chosen at its left (or Ctrl+1 to Ctrl+4).
`transom-clock alarms`, `timers`, `stopwatch` or `world` opens at that page
(the desktop's clock widget does); on its own it opens at Alarms.

- **Alarms**: each has a name, a time (written as the region writes it:
  7:00 am in Australia, 07:00 in the United Kingdom), the days it repeats
  on (none chosen: only once, at the time's next occurrence), a sound
  (Chimes, Beeps, Bell or Gentle rise, each with *Play* to hear it) and a
  snooze (none, 5, 10, 15 or 20 minutes). The switch beside each turns it
  on or off; *Edit* changes or deletes it; saving an alarm turns it on, as
  on Windows. Each shows when it rings next ("Rings in 7 h 12 min"), and
  the page's top line names the next of all. *Alarms wake the PC from
  sleep on battery too* is the one setting (off: on battery the PC sleeps
  through, as a laptop in a bag should).
- **Timers**: as many named timers as you like, each with its length
  (hours, minutes, seconds), *Start* or *Pause*, *Reset*, and a large
  countdown with a bar. *Edit* renames one (it carries on) or gives it a
  new length (it starts afresh), or deletes it.
- **Stopwatch**: *Start*, *Pause* (then *Resume*), *Lap* and *Reset*,
  shown to the hundredth of a second; laps list newest first, each with
  its own time and the total. Space starts and pauses, L marks a lap, R
  resets.
- **World clock**: your own time, date and time zone, and cities you add
  (*Add a city*: type to search the time zones by city, country code or
  zone name, as `Europe/London` is London; Enter adds the first found).
  Each city shows its time and how it stands beside yours ("Tomorrow,
  +10 h", "Today, -5 h 30 min"), summer time included, and *Remove*.

Ctrl+N adds an alarm, a timer or a city, as the page shows; Escape closes
a dialog. Every control has a name for Orca (each alarm reads as its name,
time, days and whether it is on).

Everything but the stopwatch is kept in your `Settings\clock.ini`
(`~/Settings/clock.ini`), a plain INI file, which the Clock watches: a
change made elsewhere (the desktop turning off a once-alarm after it rang)
shows at once.

Quirks and limits:

- **The desktop rings the alarms and timers, not the Clock app**, so they
  ring with the Clock closed, but only while you are signed in: signed
  out, or at the sign-in screen, nothing rings. An alarm or a timer rings
  as a notification with its sound (on the lock screen too). Those due
  together ring one after the other, each once the one before is answered
  or has rung for five minutes; one you switch off meanwhile doesn't.
- **An alarm missed by more than ten minutes** (asleep, off, signed out)
  doesn't ring: a *Missed alarm* notification names it, at wake-up or the
  next sign-in (one notification for all missed together, as a second would
  cover the first). A daily alarm missed on several days is named once.
- **Timers keep running when the Clock is closed**: a running timer is
  kept as the time it finishes, so it counts on through closing the Clock,
  signing out or restarting.
- **Waking from sleep** for an alarm is the desktop's work (R16): it sets
  the computer's wake-up alarm where the hardware has one; it can't wake
  a PC that is off or hibernating.
- **The stopwatch isn't kept**: closing the Clock loses its time and laps
  (as on Windows, where it is kept only while the app is open).
- **The sounds are built in** (made by the Clock itself); you can't choose
  a sound file of your own yet. They play through the default output at
  its volume.
- Alarm times follow the clock on the wall, summer time included: an
  alarm in the hour skipped when the clocks go forward rings an hour
  later by the clock (02:30 rings at 03:30); one in the hour that happens
  twice when they go back rings the first time.
- The world clock reads the time zones on this computer (tzdata's
  `zone1970.tab`: one zone per place with its own clock history, about
  three hundred), so a city that shares another's zone (Canberra
  uses Sydney's) is found by that city or its country code; it can't be
  given a name of its own yet.
- Opening the Clock again (from the start menu or the widget) opens a
  second window; both show the same alarms and timers.
- Timers and the stopwatch count in whole seconds in the file and in
  hundredths on screen; the screen is redrawn ten times a second only
  while the stopwatch or a timer is running on the page shown, otherwise
  once a second.

## Speakers

**Speakers** (R16) controls Sonos speakers on the home network from this
computer, as Sonos' own apps do on the local network: no Sonos account,
nothing from the internet. It is in the start menu, and the Sonos widget
opens it on its room (`transom-speakers ROOM`).

- **Rooms**, on the left: every group of rooms, with what it plays. The
  chosen group's cover, track, artist and album are at the top, with
  shuffle, previous, play or pause, next and repeat (all, or the one track,
  shown with a 1), and where in the track it is: a click on the bar goes
  there.
- **The volume**: the group's, and a mute button. **Rooms and volume**
  shows every room in the house: a tick puts a room in this group (it then
  plays the same) and taking it off sends it back to playing on its own;
  beside each room of the group are its own volume and mute.
- **Queue**: the group's queue, what plays now in the accent colour. A
  double-click (or Play) plays from a track; Remove takes one out; **Clear
  the queue** empties it; **Save as a playlist** keeps it as a Sonos
  playlist.
- **Favourites**: Sonos Favourites (stations, playlists, albums the house
  has added in Sonos' app). **Playlists**: Sonos playlists, opened to see
  their tracks. **Library**: the music library the speakers have indexed
  (artists, albums, genres, composers, tracks, and Folders, the shared
  folders themselves), opened step by step (Back returns) or searched by
  the start of an artist's, album's or track's name.
- Whatever is chosen there can be played **now** (into the queue after the
  current track, and played), **next**, **at the end of the queue**, or
  **in place of the queue**. A radio station has only Play (a stream isn't
  queued).

Quirks and limits:

- **Music services aren't browsed or searched here** (Spotify, Apple
  Music, Amazon Music, Sonos Radio ...): they let only Sonos' own apps in.
  What is in a room's queue from them plays, skips and shows as usual, and
  anything added to Sonos Favourites or saved as a Sonos playlist in
  Sonos' app plays from here.
- **Some favourites open only in Sonos' app**: those that are shortcuts
  into a service (Sonos' own "Discover Sonos Radio", for one) say so and
  can't be played from here.
- **The music library is the speakers' own index**: a shared folder is
  added once in Sonos' app (Settings, Music library). Transom's Public
  folder can be one (`roles.md`, "File sharing": `\\NAME\Public`, with
  music in its Music folder); Sonos reads it over SMB 2 or 3.
- **Speakers asks while it is open**: what the chosen group plays every 2
  seconds (the position counts on between), every group's line every 6
  seconds, and the groups every 15. A change made elsewhere (a phone, a
  button on a speaker) shows within those times.
- **Grouping, as in Sonos' apps**: the group's first room (the one that
  leads it) can't be taken out from its own group; choose another room's
  group, or take the others out.
- **A long queue shows its first 500 tracks**; the speaker keeps them all.

## Clipboard history and emoji

**Windows+V** opens **clipboard history** (R15): what you copied, newest
first, text and pictures, in any program (Transom's, Windows programs,
Flatpak apps). Click one to paste it into the window you were in (it goes
on the clipboard, and that window gets Ctrl+V). The pin keeps an item
across sign-outs (in `~/.local/share/transom/clipboard`); the cross
deletes one; *Clear all* keeps the pinned ones. It is **off until you turn
it on** in the panel (as on Windows: a copied password shouldn't be kept
unasked; `clipboard_history = yes` in your `desktop.ini`); while on, the
last 25 copies are kept in memory only, and a copy
a password manager marks as secret (`x-kde-passwordManagerHint`) never
is. *Turn off* forgets them.

**Windows+.** (or Windows+;) opens the **emoji panel**, the same panel's
other tab: search by name ("heart", "thumbs up"), or browse the groups;
the ones you used last come first. Click one (or Enter for the first
found) to type it into the window you were in.

Quirks and limits:

- Pasting is Ctrl+V sent to the window: a program that pastes with
  another key (a terminal's Ctrl+Shift+V) gets Ctrl+V instead.
- An emoji goes through the clipboard: whatever was on it is put back a
  second later, but a program reading the clipboard in that second sees
  the emoji.
- Emoji are drawn in one colour (Noto Emoji: Windows programs need an
  outline font), and skin tones aren't offered yet.
- No GIFs, kaomoji or symbols tabs; no syncing to other computers.

## Night light

**Night light** (R15) makes every screen warmer in the evening. **Quick
settings** has its tile (it turns it off, and back on to what it was);
**Settings, Display** sets it: *Off*, *On now*, *Sunset to sunrise* or *Set
hours*, and its strength (0% no change, 100% about 2700 K, as warm as
Windows' strongest). Sunset and sunrise are worked out for where the time
zone's main city is (Sydney for Australia/Sydney), so no location is
asked. The change is at once, with no fade. Kept in your `desktop.ini`:
`night_light = off|on|sunset|hours`, `night_light_strength` (0 to 100, 50
unless set), `night_light_from` and `night_light_to` (21:00 and 07:00
unless set). The compositor wakes once at the next change, not every
minute. Test: `night-light`.

It is done with each screen's gamma ramps, so it doesn't show in
screenshots or screen sharing (as on Windows), and a screen whose driver
has no gamma ramps (some virtual machines' and DisplayLink docks) stays as
it is: the desktop's log says so.

## Touchscreens

A touchscreen works as the mouse (R15), for every program: a **tap**
clicks where the finger was, a finger **moved** drags (selects text,
moves windows and icons), a finger **held still** for about half a second
right-clicks when it lifts, **two fingers** scroll, the page following
them, and **two fingers spreading or closing zoom** (R16).

**Pinch to zoom** (R16) is sent as Ctrl and the mouse wheel, as Windows
sends it to programs that aren't touch-aware: Jalousie, Photos, Quill's
document control and Windows programs that zoom on Ctrl+wheel follow it,
one wheel step for each 15 % the fingers' distance changes. Two fingers
are a pinch when their distance changes more than their middle moves,
and a scroll otherwise; a gesture stays what it started as until the
fingers lift. The window under the fingers gets the keyboard (as a touch
on Windows activates it), so it hears the Ctrl. A touchpad's pinch zooms
the same way, at the pointer (it isn't passed on as a gesture).

Not yet (said plainly): there is no on-screen keyboard, the screen doesn't
turn with a 2-in-1 or tablet, and there is no tablet mode or edge swipe.
A program that zooms on the wheel alone (a map, a game) without Ctrl
scrolls instead of zooming on a pinch. Tested on QEMU's touchscreen
(`touch`) and on a Dell Inspiron 5379 (ELAN touchscreen): taps, drags,
scrolling, the long press, after sleep, and in Windows programs; the
pinch in the VM (R16), and on the Inspiron when it is to hand.

## Region

Dates, times and numbers follow the **region** (R15; Settings, System,
*Region*, or `[system] region`): Australia, New Zealand, the United
Kingdom, Ireland, the United States, Canada, South Africa or India. By
default it follows the time zone's country (Australia when that isn't one
of these). Transom's own programs and Windows programs (through the
locale, `LANG=en_AU.UTF-8` and the others) follow it from the next
sign-in:

| Region | Date | Time | Number |
|---|---|---|---|
| Australia, New Zealand | 04/12/2026 | 3:42 pm | 1,234,567.5 |
| United Kingdom, Ireland | 04/12/2026 | 15:42 | 1,234,567.5 |
| United States | 12/4/2026 | 3:42 PM | 1,234,567.5 |
| Canada | 2026-12-04 | 3:42 p.m. | 1,234,567.5 |
| South Africa | 2026/12/04 | 15:42 | 1 234 567,5 |
| India | 04-12-2026 | 15:42 | 12,34,567.5 |

**Transom is in English only for now** (its first release): its own
windows and messages are in English whatever the region, and other
languages' keyboards work. Australia and New Zealand keep the day's
leading zero (04/12), where Windows writes 4/12.

## Windows

Windows get a Windows 11 title bar from the desktop (programs that draw
their own, such as most GTK programs, keep theirs). An X11 program's window
that has an icon of its own shows it there, beside the title (a Windows
program's, a Quill script's `icon=`; from the fifth update). The taskbar
shows the program's icon, as Windows does. Double-click the title
bar to maximise or restore; drag a window's edges or corners to resize it.

**Snapping:** drag a window by its title bar to the left or right edge of
the screen for half the screen, to a corner for a quarter, or to the top
to maximise. A shaded area shows where it will go. Dragging a snapped or
maximised window away gives it back its old size.

**Clicking a window** brings it forward and gives it the keyboard; the
click itself reaches the window too, as on Windows. Until the fourth
update a click went to whatever had been under the pointer when it last
moved: after a window opened, closed or moved under a still mouse, the
first click did nothing (or went to the window that had been there).

**When a window with the keyboard closes**, the keyboard goes to the top
window left, as on Windows (from the sixth update). It used to stay with
the window that had gone whenever other X11 windows remained, trusting X11
programs to move their own focus: a short-lived window Wine opens while a
game starts took the keyboard and went, leaving it with nothing, so no key
reached the maintainer's Starsworn and its buttons ignored clicks (a Windows
program only acts on clicks once it is the active window). Clicking an X11
window now also makes sure the X server's keyboard focus is on it. Windows
that take no keyboard in either of the X11 ways (no input hint and no
WM_TAKE_FOCUS) are given it by the desktop itself, which the window manager
library it uses (smithay) doesn't do. A program's own menus still don't take
the keyboard. This was also behind "light" clicks not registering in
Windows programs (the maintainer noticed firm clicks worked).

**Tray icons** belong to running programs: an icon whose program closed
while the taskbar was still reading it no longer stays behind as a blank
icon that does nothing (from the sixth update; signing out cleared them).
An icon a program names from its own icon folder (a StatusNotifierItem's
`IconThemePath`, as Steam's `steam_tray_mono`) is found there (R13: it
came out blank), and a changed icon (`NewIcon`) is read again. Test:
`desktop-tray`.

**The taskbar and the tray** (R13, as Windows has it): a taskbar button
stands for a program's windows that can be shown, open or minimised (a
minimised window keeps its button and its running mark). A program that
closes its window to the tray (Steam, Discord: the window hidden, not
minimised) loses its button while it goes on running in the tray; quit it
from its tray icon's menu to close it fully. Pinned, the button stays,
without the running mark under it, until a window can be shown again.
Clicking the tray icon (the program's own action) brings the window back,
and its button with it. Until R13 a hidden X11 window kept its button.
Test: `desktop-tray` (a test program hiding its window and showing it).

**A program may bring its own windows forward** while one of its windows
has the keyboard (a browser raising its window for a link from one of its
other windows, a Windows program's `SetForegroundWindow`). It can't take
the keyboard from another program: its window stays behind, and its
taskbar button shows it (since 2026-11-14, for X11 programs).

**Alt+Tab** shows a live picture of each window. **Windows+Tab** shows them
all in a grid.
Over a full-screen game, switching to another window shows that window
over the game (from the ninth update; before it the game stayed on top
and only the keyboard moved); the game is drawn alone again when you
switch back to it.

## Tips

Where Transom behaves differently from Windows, a short tip explains it in
place the first time (R13; design rule 10), in one style: a callout with a
title, a line or two, **Got it** (Enter or Space on it) and **Turn tips
off**.

| Where | What it says |
|---|---|
| The snip bar | A walk-through under the bar (Next, then Got it): choosing an area, the delay for an open menu, Pointer and Taskbar, what happens after a snip. The bar's own **Tips: on/off** switches every tip. |
| Quick settings | That Wi-Fi, sound, colours and the taskbar are a click away there, the gear opens all of Settings, and programs' tray icons sit beside it. |
| The tray | A notification the first time a program's icon appears: icons sit beside quick settings, and a program like Steam keeps running there after its window is closed (quit it from its icon's menu). Clicking or closing it is Got it. |
| Trial mode | The first trial-mode notice adds what trial mode is (safe to try, can't see or change your files, works normally once trusted). |
| The tripwire's question | What happened, what each button does, and that File history has your files from before. |
| A zip opened in File Explorer (R14) | That it opens as a folder, how to copy files out or Extract all, and that files can't be added to it there. |
| The Magnifier, the first time (R14) | A notification: Windows+Plus and Minus zoom, Windows+Esc turns it off. |

Each shows until dismissed. **Settings, Personalise, Tips** turns them all
off or on; turned on again, every tip shows again. Kept with your desktop
settings (`tips = yes|no` and `tips_seen` in
`C:\Users\NAME\Settings\desktop.ini`), so the compositor's snip bar,
the shell and transom-bottle agree. The taskbar can't show a callout above
itself (it is a fixed-height layer), so the tray's tip is a notification.
Tests: `snip-tool` (the walk-through and Tips off), `screenshot`.

## Widgets

Widgets (R16) sit on the desktop, over the wallpaper, where you put them,
as Windows 7's gadgets did; there is no widgets panel. Right-click the
desktop (or hold a finger on it) and choose **Add widgets…** for the
gallery: **Clock**, **Weather**, **Sonos**, **System monitor** and
**Sticky note**. Drag a widget by any part that isn't a control to move
it; right-click it for its menu (its **Settings…**, **Remove**, and
Open Clock, Open Task Manager, Refresh or Look for speakers again by
kind). They are seen when windows are moved aside or minimised, or with
Windows+D. Each account has its own, per screen, in
`~/Settings/widgets.ini`.

Every widget's settings have its **size** (small, medium, large), how
**see-through its background** is (from solid to none at all, any step
between), **Borderless** (no frame, shadow or rounded corners: only what
it shows) and **Shadow under text**, which keeps text readable over a
light or busy wallpaper when the background is see-through. They follow
light and dark and the accent colour, and screen readers name each one
and what it shows.

- **Clock**: analogue in five faces (with numerals; basic, with the
  hours marked; minimal, the hands alone; a station clock; dotted) or
  digital in four fonts shipped with Transom (Selawik, Selawik Light,
  Cascadia Mono, DSEG7's seven segments); seconds if you want them (the
  seconds hand in the accent colour), the date short (16/12/2026) or in
  full (16 December 2026; December 16, 2026 in the United States and
  Canada regions), up to three other cities' times (chosen from the
  time zones, "tomorrow" or "yesterday" beside them when the day differs)
  and the next alarm. 12 or 24 hours as the region writes them. A click
  opens Clock.
- **Weather**: now, and today and the next three days' highs, lows and
  skies, from **MET Norway** (the Norwegian Meteorological Institute's
  free forecast, credited on the widget). The place is chosen in its
  settings by typing a town's name: the list of about 34,000 places
  (GeoNames, CC BY 4.0) is on the computer, and only the place's
  coordinates, rounded to about a kilometre, are sent, with the program's
  name ("Transom"). It starts with your time zone's city. Degrees are
  Fahrenheit in the United States region and Celsius elsewhere. It asks
  every 30 minutes while it can be seen; a click opens the place's page
  on yr.no.
- **Sonos**: what a Sonos room (or group of rooms) plays, its cover, play
  or pause, previous and next, and the group's volume; the room's name
  chooses another room; a click elsewhere on it (or Open Speakers in its
  menu) opens **Speakers** on that room. Speakers are found on this network by mDNS while
  local network discovery is on (the default), and asked over the local
  network only while the widget can be seen; no firewall change, nothing
  from the internet, no Sonos account. Sonos speakers on S1 and S2 both
  answer.
- **System monitor**: the processor, memory, graphics (AMD cards, which
  say how busy they are; not shown for Intel's or NVIDIA's) and network
  over the last minute, as Task Manager reads them; a click opens Task
  Manager.
- **Sticky note**: plain text in six colours; the • button starts a list
  line. Each note is a text file in `Documents\Sticky notes`, so File
  history keeps it; changes are saved a moment after you stop typing.

Quirks and limits:

- **Nothing is asked or redrawn while the desktop is covered**: while a
  window is maximised or full screen (on any screen), the clocks and
  monitors stop and the weather and Sonos aren't asked. A window merely
  covering a widget doesn't count.
- **A note takes typing when clicked**: while there is a note, clicking
  the desktop gives it the keyboard (as clicking the desktop does on
  Windows), so a click on bare desktop takes it from the window that had
  it.
- **No bold, pictures or checklists in notes** (R16); a note's file can be
  edited in Notepad too, and the note shows it at the next sign-in.
- **The weather widget needs the internet**; without it, it says so and
  keeps the last forecast with its time.
- **The Sonos widget plays, pauses and skips what the room has**: music is
  chosen in Speakers (below), or in Sonos' own web app (play.sonos.com in
  Jalousie).
- **Widgets made as Quill pages** come later; widgets.ini already keeps a
  widget as a kind and its settings for them.

## Notifications

**A program paused by the ransomware tripwire** (R12, `security.md`)
isn't a notification but a window of its own, *"Program X was paused"*,
with **Stop it**, **Let it continue** and **Always allow for this
program**; it closes by itself once answered elsewhere (Settings'
Security page, `transom security answer`). File history's reminders
(no backup for some days, a full backup drive) are notifications.

Programs' notifications appear at the bottom right for a few seconds, then
wait in the notification centre (the bell, or Windows+N) until dismissed.
A dot on the bell means there are new ones. Clicking a notification does
what the program offers (opening a download, a chat ...).

Scripts can send one with `transom-notify "Summary" "Body"`.

## Screenshots and screen sharing

(R12; the design and what was tested are in `screen-sharing.md`.)

**Print Screen** takes every screen as one picture, saves it in
Pictures\Screenshots as "Screenshot 2026-12-04 143015.png" (the local
time, " (2)" added when taken) and copies it, with a notification;
clicking the notification opens it in the markup window.

**Windows+Shift+S** freezes the screens, dims them and shows a bar:
**Rectangle** (drag), **Window** (click one), **Full screen** (click a
screen), **Pointer: off/on** (kept in `~/Settings/screenshot.ini`, for
Print Screen too; off by default, as on Windows), **Wait 3 s** and **Wait
5 s** (the screens are live meanwhile, with a countdown in the top right
corner that is never in the picture, to catch an open menu or a
tooltip), and ✕. Esc or a right click cancels. The picture is saved and
copied as with Print Screen.

**The markup window** ("Snipping Tool", `transom-screenshot edit FILE`):
Arrow, Rectangle, Highlighter, Text, Blur, Black out and Pen (freehand,
R16) (keys 1 to 7), five colours, Undo (Ctrl+Z), Redo (Ctrl+Y), Copy (Ctrl+C) and Save
(Ctrl+S), which starts on the snip's own file so a redacted copy replaces
the original (the dialog asks first). Black out and Blur replace the
pixels in what is copied or saved (Blur is a 16-pixel mosaic, so nothing
of the detail is left); until saved over, the snip as taken stays in its
file, which the window says.

**Sharing the screen** with an app (a video call in Jalousie, OBS, a
Flatpak app) always asks first, on a picker drawn by the desktop itself:
"*App* wants to share your screen", then the screens and windows to
choose from; Esc cancels. Nothing is remembered: the next share asks
again. While a share runs, the shared screen or window has a yellow
border (never in the shared picture) and the taskbar a yellow sign with
**Stop**, which ends it whatever the app does. The lock screen, the
sign-in screen and the password prompt are never shared: the stream
turns black while they show.

## For other programs

| Command | Does |
|---|---|
| `transom-notify SUMMARY [BODY]` | A notification, as above |
| `transom-open FILE-OR-FOLDER-OR-ADDRESS` | Opens it as double-clicking it in File Explorer does: folders in File Explorer, text in Notepad, Windows programs in a bottle, anything else with the first app that takes its type; a web address in the web browser (Jalousie), another address with the app that takes its scheme. Also called `xdg-open`, the name Linux programs use |
| `transom-pick open\|save [--name FILE] [--start FOLDER] [--filter "LABEL\|ext,ext"]...` | Transom's Open or Save as dialog; prints the chosen path, or exits 1 when cancelled. One file at a time, no folders. Jalousie uses it for pages' file choosers |

## Light and dark

Transom's own look is dark: "carbon" near-black greys, a honeycomb
wallpaper with a neon glow (the light look's is plain), and a burnt-orange accent (#ff6b1a), unlike
Windows' light blue default. Quick settings (Windows+A) switch to light
(warm pale greys, the same orange). Every Transom program and the title
bars follow at once.

**Colour schemes**: quick settings' *Colours* swatches change the accent
and the wallpaper's glow together: *Sienna* (Transom's own burnt orange),
*Raspberry*, *Mint*, *Navy* (electric blue on a darker blue glow),
*Lemon*, *Indigo* and *Morello* (dark cherry, on a deeper red glow; from
the fourth update).
Transom's own icons follow the accent too: the start button, File
Explorer, Terminal, Notepad, Task Manager, Software, Home and This PC, as
do the Alt+Tab highlight, the password prompt (its title band and buttons,
from the ninth update; before it the band was always Sienna) and the lock
screen's glow and picture ring (also from the ninth update). The sign-in
screen keeps Transom's own orange: it shows before anyone's settings are
known.
*Clear taskbar* lets the wallpaper show through the taskbar.

**Your own background**: right-click a picture (PNG or JPEG) in File
Explorer, *Set as desktop background*; or a folder, *Use for desktop
slideshow*, to show its pictures in turn (a new one every 30 minutes,
`wallpaper_minutes`). Right-click an empty part of a folder, *Transom's own
desktop background*, to go back.

All of these are also on Settings' **Personalise** page (a picture chosen
with the Open dialog; a slideshow's folder with the same dialog in its
folder mode, *Select folder*). The pointer speed (mice too) and the
touchpad's settings have their own page, **Mouse and touchpad**, from the
tenth update (`transom-settings mouse`; they were on Personalise before):
pointer speed, *Tap to click*, *Tap with two fingers to right-click*,
*Reverse scrolling* and *Off while a mouse is plugged in*.

The settings are in `C:\Users\<name>\Settings\desktop.ini`:

```ini
[desktop]
; dark (the default) or light
theme = dark
; centre or left
taskbar = centre
; the accent colour, #rrggbb
accent = #ff6b1a
; pinned apps (their desktop file names), taskbar and start menu
pinned = transom-explorer, transom-terminal
start_pinned = transom-explorer, transom-terminal, transom-notepad, transom-taskmgr
; the touchpad (quick settings' tiles): tapping clicks; the page follows
; the fingers ("natural" scrolling)
touchpad_tap = yes
; a two-finger tap right-clicks (no: a middle click, and three fingers
; right-click; tenth update)
touchpad_two_finger_tap = yes
touchpad_reverse_scroll = no
; the touchpad does nothing while a mouse is plugged in
touchpad_off_with_mouse = no
; mice and touchpads: -100 (slowest) to 100, 0 the device's own (Settings,
; Personalise, Pointer speed; from the eighth update)
pointer_speed = 0
; colour scheme: sienna (the default), raspberry, mint, navy, lemon,
; indigo or morello; it sets
; the accent (unless accent = is set too) and the wallpaper's glow
scheme = sienna
; the wallpaper shows through the taskbar
taskbar_clear = no
; a picture, or a folder of pictures shown in turn; empty for Transom's own
wallpaper =
wallpaper_minutes = 30
```

## Screens coming and going

Screens can be plugged in and out while you work (`hardware.md`,
Screens). What happens to the desktop (R12 patch, 2026-12-06):

- **A screen that drops off for a moment keeps everything.** Many
  monitors, HDMI ones especially, disconnect for a second or two as they
  wake from standby (after sleep, or when the screen turns back on). The
  compositor keeps a screen that has gone for 5 seconds: if the same
  monitor comes back on the same connector in that time (the same EDID,
  the monitor's own description, where it gives one), it is the same
  screen to programs, so windows stay where they were and the taskbar and
  wallpaper are simply there again.
- **A screen that stays away is removed** after those 5 seconds: windows
  on it move to the others, and the taskbar moves to the main screen if
  the screen that went had it.
- **When the only screen goes**, the taskbar and the wallpaper wait, and
  go on the next screen to appear. Until this update they were lost: a
  desktop with an HDMI monitor that took longer than that to come back
  after sleep showed a plain white screen with no taskbar until you
  signed out (the start menu and new windows still worked). The desktop
  shell also shows its taskbar and wallpaper again by itself if the
  compositor ever closes them.

**Quirks and limits**

- **Unplugging a screen takes 5 seconds to show**: its windows (and the
  taskbar, if it was the main screen) stay where the screen was until
  then; the start menu and other flyouts opened meanwhile open on the
  screens still there.
- **A different monitor plugged into the same connector within 5
  seconds** is told apart by its EDID; two monitors that give none (or the
  same one) are taken for the same screen, with its old position.
- **A screen that comes back on another connection of the graphics card**
  (a different CRTC) is set up as a new screen, as before.

## The secure prompt

When a program you started on the desktop asks for a system change
(installing for everyone, changing a service, `transom admin ...` in
Terminal), the desktop itself asks: the screen dims and a prompt shows
what is being changed and which program asked. Depending on your account
(see `accounts.md`) you confirm (live disc), type your own password
(administrator), or an administrator types theirs (standard account).

While the prompt is up, no program can draw over it or see what is typed:
the compositor draws it itself, above everything, and keeps the keyboard
and mouse. The password goes straight from the compositor to
transom-authd; the program that asked never sees it.

Its heading says what is asked: "Do you want to allow this change?" for a
system change, "Confirm it's you" when nothing changes and only your
password is checked (Jalousie showing, copying or exporting a saved
password, or opening the vault).

Requests from a text console or SSH ask in that terminal instead.

## Mail

Transom has no mail program of its own and no mail server (R13). Two ways
to read mail:

- **Webmail** in Jalousie (Outlook on the web, Gmail, a company's own),
  as any web site (Jalousie's tests).
- **Thunderbird**, from the Software app (Flathub), for mail accounts
  (IMAP, Exchange through its add-ons). It installs as any Flathub app;
  the VM tests have no internet, so Thunderbird itself is to be tried on
  real hardware (mail links' routing to it is tested, below).

**Mail links** (`mailto:`, a mail address clicked on a page or in a
program) open in the mail app that takes them (Thunderbird does, once
installed); or, if you give your webmail's page in Settings, Personalise,
*Mail links* (with `%s` where the address goes, e.g.
`https://outlook.office.com/mail/deeplink/compose?to=%s`), in that page,
which wins over an app. With neither, a link says so: *No mail app opens
mail links*. The setting is yours (`mail_web` in
`C:\Users\NAME\Settings\desktop.ini`). Test: `guest-mail`.

## Drive letters

| Drive | What it is |
|---|---|
| `C:\` | Transom: `C:\Users` (everyone's files, `/users`), `C:\Programs` (`/apps`), `C:\Config` (settings, `/config`, read-only) |
| `D:\`, `E:\` ... | Other drives: USB sticks, other partitions, discs, mounted at `/volumes/D` ... |

A drive gets the first free letter from D: when it first appears, and
keeps it: the letters are stored by the drive's UUID in
`/config/drives.ini`. `transom admin drive letter D F` makes drive D:
drive F: from then on (refused while its files are open, or F: is taken).

To remove a drive safely: File Explorer, This PC, right-click it, Eject,
or `transom eject D`. No password is needed at the computer itself. A USB
drive is switched off at its USB connection, as Windows does: it stays off
(and out of File Explorer) until it is unplugged and plugged in again.
`transom drives` lists the drives.

**Partitions Windows gives no letter get none here either** (from the
tenth update; before, the recovery and makers' partitions of the
maintainer's laptops became D:, E: and F:): Windows' recovery partition,
the Microsoft reserved partition, partitions marked *no drive letter*,
*hidden* or *required by the platform* (makers' tool and recovery
partitions), the *System Reserved* volume on older (MBR) disks, and MBR
partitions of the recovery, diagnostics, hibernation and hidden types.
They are left alone entirely: not mounted, not listed.

**A drive locked by BitLocker** (Windows' encryption; most newer laptops
have it on for their Windows partition, as *device encryption*) is listed
with its letter as *locked by BitLocker* (File Explorer's This PC,
`transom drives`; from the tenth update, before which it was left out
without a word). From R12 it can be unlocked: double-click it in This PC
and type its **password** or its 48-digit **recovery key** (from the
Microsoft account it was saved to, a printout or a USB drive; with or
without the dashes), or `transom unlock E` in Terminal. It opens
**read-only** (cryptsetup's BitLocker support, then the NTFS driver),
listed as *BitLocker, unlocked*, and stays open until it is ejected
(an internal drive is then locked again) or the computer restarts. No administrator is needed at the computer, as on
Windows: the password is the check. Test: `drives-bitlocker`.

FAT, exFAT and NTFS drives can be read and written by every account.
Drives with Linux file systems (ext4, btrfs, xfs) keep the owners and
permissions stored on them. Discs are read-only.

**A USB drive with a Linux file system waits until it is opened**: File
Explorer's This PC shows it as *not opened*, and double-clicking it opens
it (or `transom mount E`; no password at the computer itself). Once opened, the
same drive opens by itself whenever it is plugged in again (it is known
by its UUID, as its drive letter is). A crafted
Linux file system is a known way to attack the kernel, and Windows doesn't
open these at all (the maintainer, 2026-11-24). FAT, exFAT and NTFS drives and
discs open as soon as they're plugged in, and approved internal disks
whatever their file system.

**Network drives** (R13): a Windows share opens as a drive of your own.
Type its path in File Explorer's address bar (`\\server\share`, or
`\\server\share\folder`), or `transom net use //server/share` in
Terminal (`transom net use H: //server/share --user 'CORP\alice'` for a
letter and another name; `transom net` lists them; `transom net use H:
/delete`, or File Explorer's right-click *Disconnect*, takes one away).

- **Your domain sign-in opens it** when the computer is in a domain and
  you signed in with a domain account (Kerberos: no password asked);
  otherwise, or when that isn't accepted, File Explorer asks for a name
  (`DOMAIN\name` or `name`) and password.
- **A domain user's AD home folder** (their account's home folder and
  drive in AD) is their **H:** (`[domain] home_drive`) from sign-in, with
  their domain sign-in; offline it isn't there.
- **It is yours alone**: mounted with your user number, readable and
  writable only by you (not by other people signed in, whose File
  Explorer doesn't list it); Windows programs see it by its letter as
  other drives. It gets the first free letter from Z backwards, as
  Windows maps drives.
- **It goes when you sign out**, and isn't remembered for the next sign-in
  (apart from the AD home drive). A limited account's network drives are
  places where nothing runs, as its other drives.
- Through the kernel's SMB client (SMB 2 and 3; Kerberos tickets through
  cifs-utils' `cifs.upcall`); transom-volumes mounts it, asked by authd,
  which checks who asks.
- Test: `domain-signin` (the AD home drive and a share by its path).

**A new internal disk needs an administrator's approval** (R13): a disk
put inside the computer (or connected internally while it runs) gets its
letter, but File Explorer's This PC shows only *Local disk (E:), needs an
administrator*: nothing of what is on it, not even its name, and it isn't
mounted at all until approved. Double-clicking it (or `transom mount E`)
asks for an administrator on the secure prompt, naming the disk's model and
size; approved, it opens for everyone, now and whenever the computer
starts. This is on every computer, not only those with limited accounts
(`accounts.md`): someone who can open the case shouldn't be able to bring
files (or a crafted file system, a known way to attack the kernel) to
everyone that way.

- **A disk is known by what its own firmware reports**: its World Wide
  Name, or its model and serial number (as udev reads them), which
  survive reformatting; a file system's ID can be copied onto another
  drive, so it isn't used. Only a disk that reports none (some virtual
  disks) is known by its partition table's ID, or by the volume's.
- **Disks already inside the computer are approved by themselves** the
  first time Transom starts with approvals (the R13 update, or a new
  install): those found while it starts (`[approval] started` in
  `/config/drives.ini` marks that this happened). On the live disc, with
  nowhere to keep it, that is every start.
- `transom drives approved` lists the approved disks (`[approved]` in
  `/config/drives.ini`); `transom admin drive forget ID` withdraws one:
  its drives close (files still open on them stay usable until closed)
  and wait for approval again. Settings will list them too (R13, with
  the USB allow-list).
- **USB drives aren't affected** by this; R13's next step controls them
  for limited accounts. An eSATA or hot-plug bay that the kernel calls
  removable counts as USB here.
- Test: `drives-approval`.

**On the live disc, the PC's own disks are read-only**: trying Transom out
doesn't change them (even mounting a FAT or NTFS drive writable marks it as
in use). Files can be copied off them, onto a USB stick for example. USB
sticks and other removable drives stay writable. `transom drives` shows
*(read-only)* after such a drive's path. An installed Transom mounts them
writable, as Windows would.

**An NTFS drive that wasn't closed properly is read-only** until Windows
checks it: one pulled out while in use, or in use when the computer
crashed or lost power (Windows' fast start-up leaves its disks the same
way). The kernel's NTFS driver won't write to it, since that could damage
what is on it. Its files can still be read and copied off. The desktop
says so when it appears (*Check now*), and File Explorer's status bar does
on the drive. To write to it again, repair it: the notification's *Check
now*, or File Explorer's right-click on the drive, *Check and repair…*
(`transom admin drive repair D` at the console), or Windows' chkdsk.

**C: is checked at start-up**, before it is opened, as Linux systems
check their disks: in a moment when it is clean (only its summary is
read), in full when the kernel has marked it as having errors, with a
progress bar on the screen (a few minutes on a large drive). What the
safe repairs can't fix is repaired fully, as chkdsk /f would. Its
right-click *Check and repair at next restart…* (in This PC or the
navigation pane; `transom admin drive repair C`) marks it for that full
check: C: is always in use, so it can't be checked while Transom runs, as
Windows' system drive can't. Until the fourth update nothing checked C:
at all.

**Shutting down closes every drive.** Until the fourth update C: (whose
disk is also mounted at `/users`, `/apps` and `/var/lib/flatpak`) and the
drives under `/volumes` stayed mounted to the end, so each start replayed
their journals ("recovery complete" in the kernel's log): safe, as that is
what the journal is for, but a clean shutdown shouldn't need it.

**Check and repair…** (any drive but C:, as Windows' Check) closes the
drive, looks for errors without changing anything and shows what it
found; *Repair* then fixes them, and the drive is mounted again. It asks
on the secure prompt. NTFS drives are checked with ntfsck
(ntfsprogs-plus), exFAT with fsck.exfat, FAT with fsck.fat, Linux drives
with e2fsck. A large drive takes a while; files open on it stop it
(close them first). The kernel's driver
also marks a drive this way itself when, opening it for writing, it
finds errors in it (the Dell M4700's data SSD, which had been Windows'):
from then on only Windows' check clears it, though Transom read it a
moment before.

## File Explorer

Windows+E, or the taskbar. The navigation pane on the left has your user
folders, the Recycle Bin, This PC and the drives, as a tree: the arrow
beside a folder or drive shows the folders inside it without leaving the
one you are in. A drive plugged in or ejected appears or goes at once. The
address bar takes
drive-letter paths (`C:\Users\robin\Documents`) or real ones
(`/users/robin`). The search box filters the folder shown.

| Keys | Does |
|---|---|
| Enter, double-click | Open (folders in place; files with their app) |
| F2 | Rename |
| Delete | To the Recycle Bin (Shift+Delete deletes permanently, after asking) |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste (also between File Explorer windows) |
| Ctrl+A | Select everything |
| Ctrl+Shift+C | Copy as path (tenth update) |
| Ctrl+Shift+N | New folder |
| Ctrl+N | New window |
| Backspace | Back |
| F5 | Refresh |

Right-click for the same and Properties. From R12 (`security.md`): a
Windows program in trial mode has **Trust this program**, and the
people's own files and folders have **Previous versions…** once a backup
drive is chosen: File history's copies of it on the drive, newest first,
each restored in place (**Restore**) or beside it as "Name (5 Dec 2026
14.00)" (**Restore beside it**); the drive must be plugged in. Right-clicking a folder or drive
in the navigation pane offers Open, Open in new window, Paste (into it),
Eject (USB drives), Check and repair and Properties (C: too, from the
fourth update: Check and repair at next restart, and Properties); on the
Recycle Bin, Open and Empty
Recycle Bin. A copy or move opens its own
window, as on Windows: while it counts what there is to copy, how many
files and how much it has found so far; then how far it has got, the
speed, about how long is left and the file being copied, with Cancel.
Several can run at once, and closing File Explorer's window doesn't stop
them (closing the copy's window cancels it). A file that can't be copied
(a name the drive won't take, a read error) doesn't stop the rest: what
went wrong is listed at the end, in a list that scrolls (the first 500),
with OK or the window's X to close it. Files keep their modified dates.

**Dragging** works as on Windows, within one File Explorer window: drag
files or folders onto a folder in the list, onto a folder or drive in the
navigation pane, or onto the Recycle Bin. A label beside the pointer says
what will happen (*Move to Documents*, *Copy to SEAGATE (H:)*); where
they can't go (onto themselves, a read-only drive) it shows only their
name. Within one drive they move; to another drive they are copied. Hold
**Ctrl** to copy or **Shift** to move instead (before letting go). Escape
cancels the drag. A drag that starts on one of several selected items
carries them all; a plain click on a selected item selects only it when
the button is let go without a drag (until the third update the press
itself did that, so only the one item was dragged).

The navigation pane's tree follows changes in the folder shown (a new
folder, a rename, a delete, a copy arriving); until the third update it
showed them only once its branch was closed and opened again.

**Hidden items** (View): names starting with a dot, as on Linux, and
`lost+found` at the top of ext4 drives (such as a data drive Transom
formatted): the disk check's folder for pieces of files it recovers after
a crash, normally empty, which only the system can open (as Windows hides
System Volume Information). Leave it be: the disk check expects it.

When names clash, File Explorer asks what to do. Folders are merged into
the ones already there, as on Windows:

| Choice | Files already there |
|---|---|
| Replace them | replaced |
| Skip identical files | left if they have the same size and date; the rest are copied over them |
| Keep both | everything goes in beside, as "name - Copy" |

*Skip identical files* finishes a copy that stopped part-way (a crash, a
drive pulled out): the files that arrived whole are left, and a file cut
off in the middle has the wrong size and date, so it is copied again.

Properties opens at once; for folders, the size and the number of files
count up while it looks through them. From the tenth update the sheet
shows the item's icon and name, then its details as label and value
rows; a drive's has a ring of used space (in the scheme's accent, the
free part grey), with used space, free space and capacity beside it, in
both units and bytes. A drive locked by BitLocker has no ring (its space
can't be read).

**Copy as path** (tenth update; right-click on files, folders and drives,
in the list or the navigation pane, or Ctrl+Shift+C): the full
Windows-style path goes to the clipboard in double quotes, as Windows
copies it (`"C:\Users\robin\Documents\notes.txt"`, `"D:\"`), one line
each when several are chosen, ready to paste into Notepad, a terminal or a
message. A path outside the drives (only reachable by typing a real path
such as `/tmp` into the address bar) is copied as the real path.

**Show folder sizes** (tenth update; right-click on a drive, a folder or
a folder's empty space, in the list or the navigation pane): what takes
the room, in a window of its own, as it can take a while on a big drive
(it isn't part of Properties for that reason). It counts in the
background, filling in as it goes, with Cancel, and Rescan afterwards.
Two views of the same count, switched with the Map/Tree button:

- **Tree**: each folder and file with a bar for its share of the folder
  above, its size, the files inside and when anything in it last changed,
  biggest first. Folders open in place (the arrow, or double-click); a
  folder with more than 300 items lists its biggest 300 and a line for
  the rest.
- **Map**: each item is a rectangle sized by its share, folders coloured
  each their own and showing their own items inside; files coloured by
  kind (pictures orange, video red, music green, documents blue, archives
  and disk images purple, programs teal, others grey). Click a folder to
  go into it, Up to come back.

*Show size on disk* switches both views from the files' lengths to the
room they take on the drive. Right-click an item for Open in File
Explorer, Properties, and Send to Recycle Bin (once the count has
finished; not for the folder it started from). `transom-explorer --sizes
D:` (or a folder) opens only this window.

It counts the way Windows' own tools do, where Linux could count
differently: a file with several names (hard links) counts once; links
(Transom's shortcuts) aren't followed and count as nothing, so they can't
count anything twice or loop; it stays on the drive it started on (a
drive mounted inside it is listed as *another drive, not counted*); a
sparse file (a virtual disk, a download in progress) counts its full
length as size but only what it holds as size on disk; and a folder your
account may not open is marked *can't be read* and the total says how
many there were, rather than leaving them out without a word. On C: it
counts Users, Programs and Config, the folders C: shows.

When you start a program from the start menu, taskbar, search or Run, the
pointer shows a turning circle until its window appears (at most 7
seconds), as Windows' "working in background" pointer does.

Files open with: text files in Notepad; folders in File Explorer; other
types with the first installed app that says it handles them; otherwise
their folder is shown.

## Opening files

Double-clicking a file opens it with, in this order: File Explorer for an
archive (R14: a zip, 7z, RAR or tar file opens as a folder, below); a
Windows program in a bottle (for `.exe` files: run where they are, or
installed if an installer; bottles.md); Media Player for video and music
(R14, below, as Windows' default: another player is in the file's *Open
with*); Notepad for text; **a Transom program that claims the file's
type** (Quill for Transom for `.qll`, Photos for pictures); a type a
Windows program registered in its bottle (its default action); otherwise
File Explorer shows the file's folder. A Transom program's claim comes
before a Windows program's registration (from the fifth update), so
uninstalling the Windows program leaves the type working (quill.md,
Moving from Windows Quill).

**A file's type** comes from its extension: Transom's own short list first
(text, pictures, `.qll`, `.sl3` ...), then the freedesktop file-type
database every Linux app uses (shared-mime-info, in the image from the
sixth update) and the types apps add to it, Flatpak apps among them. So a
LibreOffice document (`.odt`, `.ods`, `.docx`) opens in LibreOffice once it
is installed from Software. Until the sixth update only the short list was
known, and such files opened nothing. Types are told apart by extension
only, not by looking inside the file.

### Zip files and other archives

A zip file opens as a folder (R14), as on Windows: double-click it to see
inside, open its folders, open a file (a copy is taken out into your cache
and opened: changes to it aren't saved back), or copy files out (Ctrl+C
then paste, or drag them out). As Windows 11 does, 7z, RAR, tar (`.tar`,
`.tar.gz`, `.tgz`, `.tar.xz`, `.tar.zst`) and cabinet files open the same
way. Through libarchive.

- **Extract all...** (right-click an archive, or inside it): asks where,
  offering a folder of the archive's name beside it, extracts with
  progress (Cancel stops it), then shows the files. A file already there
  is kept and the extracted one named " (2)", as copies do. A protected
  archive asks for its password.
- **Compress to ZIP file** (right-click files and folders): a zip beside
  them, named after the first (or the folder for several), then renamed in
  place as Windows lets you.
- **Safe to open**: an archive can't put a file outside the folder it is
  extracted to (entries named `..\..\` or with a drive letter are refused),
  and links inside an archive are left out.

**Quirks and limits**

- **Archives are read-only in File Explorer**: files can't be added to a
  zip, renamed or deleted inside it (Windows can); make a new zip with
  Compress to ZIP file instead.
- Compress to ZIP file makes zips only (Windows 11's 7z and tar choices
  aren't there).
- Dragging out of an archive is limited to 64 MB at a time (a copy is made
  as the drag starts); for more, copy and paste or Extract all, which show
  progress.
- bzip2-compressed archives (`.tar.bz2`, and zips using bzip2) don't open:
  Transom's libarchive is built without bzip2.
- A large tar.gz or 7z is read through once to list it, which takes a
  moment; the list is kept while File Explorer stays open.
- Test: `explorer-zip`.

### Phones

A phone (or camera, or music player) plugged in by USB shows in This PC as
a drive (R14): *Phone model (E:), not opened*. Unlock the phone, choose
**File transfer** on it when it asks how to use USB, then double-click the
drive: its storage opens as folders (DCIM for photos, Download ...), to
copy files off or onto it. Through MTP (libmtp's device list and
android-file-transfer's file system); unplugging it closes the drive.

- For limited accounts it is a removable drive like any other: blocked
  until an administrator allows it (`accounts.md`, Limited accounts).
- Each time it is plugged in it waits to be opened (the phone must be
  unlocked first).

**Quirks and limits**

- **One phone at a time** works reliably; several at once are told apart
  by serial number, which some phones don't give.
- Copying is slower than to a USB stick (MTP sends files one by one), and
  a large folder takes a moment to list.
- Files can't be changed in place on some phones: a document opened from
  the phone and saved is written back whole, or saved elsewhere first.
- iPhones share only their photos (as a camera) and aren't supported yet.
- Test: `phone-mtp` (QEMU's MTP device).

## Media Player

Transom's player for video and music (R14; `transom-media`, *Media Player*
in the start menu), the default for video and music files as Windows'
Media Player is (another player, a Windows program's or a Flatpak's, is in
the file's *Open with*). Through GStreamer, with FFmpeg's decoders and the
graphics card's video decoder where GStreamer has one.

- **Video** fills the window, keeping its shape; double-click or F11 for
  full screen, where the controls hide after 3 seconds without the mouse
  moving. A video keeps the screen awake while it plays.
- **Music** shows the song's cover (from the file, or `cover.jpg`,
  `folder.jpg` and the like in its folder), title, artist and album, and
  plays on through the folder's songs.
- **Previous and next** go through the other video and music files of the
  folder, by name.
- **Subtitles**: a subtitle file beside the video (same name, `.srt`,
  `.vtt`, `.ass`, `.ssa`, or `name.en.srt` and the like) is shown at once;
  subtitles in the file are chosen from the subtitles button, with its
  audio tracks.
- **Keys**: Space (or Ctrl+P) plays and pauses, Left and Right go back and
  forward 5 seconds (with Ctrl, 30), Up and Down change the volume, M
  mutes, Ctrl+F and Ctrl+B are next and previous, F11 or F is full screen
  and Esc leaves it, Home goes to the start, Ctrl+O opens a file.
- The volume is remembered (`C:\Users\NAME\Settings\media.ini`).

**Quirks and limits**

- No playlists of your own, library, or DVD and Blu-ray menus (a DVD's
  files play as files).
- Subtitles are drawn as plain text: their own colours, positions and
  fonts are left out.
- Videos are drawn by Transom's software renderer, scaled by GStreamer to
  the window; on old computers full screen at 4K may drop frames.
- Media keys on keyboards and headsets don't reach it yet.
- With no sound device (none fitted, or PipeWire not running), it plays
  on without sound and says so, as Windows' player does.
- Test: `media-player`.

## Terminal

A text console window running bash, in Windows Terminal's colours (with
an orange cursor and selection) and Cascadia Mono. `transom-terminal --
COMMAND` runs a command instead.

| Keys | Does |
|---|---|
| Ctrl+C | Copies the selection, or interrupts the program if nothing is selected |
| Ctrl+V, Ctrl+Shift+V | Paste |
| Right-click | Copies the selection, or pastes |
| Shift+Page Up / Down | Scroll back through earlier output |
| Mouse wheel | Scroll back |

## Photos

Double-clicking a picture (PNG, JPEG, GIF, BMP, WebP) opens it in Photos,
Transom's picture viewer. ‹ and › (or the arrow keys, or the window's left
and right edges) go through the folder's other pictures; + and − zoom, *Fit*
(or 0) fits the window, Ctrl+wheel zooms, a double-click or F11 is full
screen. A JPEG is turned the way its camera's orientation tag says; an
animated GIF plays.

Light editing: *Rotate left* / *Rotate right* (Ctrl+R), *Flip*, *Crop* (a
box to drag by its middle and its corner: free, 1:1, 4:3 or 16:9; Enter
applies), *Resize* (pixels or a percentage, proportions kept). *Save a copy*
(Ctrl+Shift+S) saves beside the original as "name - edited" (PNG, JPEG at a
quality chosen, lossless WebP or BMP); *Save* (Ctrl+S) replaces the
original, after asking. *Delete* sends the picture to the Recycle Bin; *Set
as background* makes it the desktop's. *Mark up* (R16) opens the picture
in the screenshot tool's markup window (arrows, boxes, the highlighter,
text, a pen for drawing freehand, blur and black out); its Save starts
beside the picture, on the picture itself for a PNG (asking before
replacing it) or a PNG of the same name for other kinds (the original
kept), and Photos shows what was saved when the window closes. A picture
edited in Photos is saved first. Painting, layers, filters and
retouching aren't Photos' job: Flatpak apps do them (Pinta, the closest to
Paint.NET; Krita; GIMP), as VLC or mpv play videos.

## Scan

**Scan** scans a page from a scanner's glass, or every page in its document
feeder, into a PDF (a feeder's pages in one PDF), a JPEG or a PNG in your
Documents or Pictures folder: choose the scanner (network or USB),
the source, the paper size (kept for next time; A4 at first, Letter in
North America), colour or greyscale and the resolution, preview from the
glass, then scan. It works with the scanners SANE reaches; how they are
found, and its quirks: `hardware.md`, Scanning. Choosing another source
asks the scanner again what that source can do (a feeder often offers
fewer resolutions than the glass); the colour and resolution chosen stay
where it has them, and otherwise go back to the default (300 dpi).
Every scanimage command Scan runs, and what a failing one said, is written
to the session's log (`desktop.log` in the runtime folder, lines starting
`transom-scan:`).

## Notepad

Plain text, in the manner of Windows 11's Notepad: File (New, New window,
Open, Save, Save as), Edit (Undo, Redo, Cut, Copy, Paste, Find, Find next,
Find previous, Replace, Go to, Select all, Time/Date), View (Zoom, Status
bar, Word wrap). The status bar shows the line and column, the zoom, the
line endings and the encoding.

A file's encoding (UTF-8, UTF-8 with BOM, UTF-16, or ANSI/Windows-1252 for
older files) and line endings (Windows CRLF, Unix LF, old Mac CR) are kept
when it is saved.

## Task Manager

Ctrl+Shift+Esc.

| Page | Shows |
|---|---|
| Processes | Every process: name, ID, user, what started it (the same as `transom ps`; anything Transom can't account for is shown in red), processor and memory use. End task asks the program to close, then stops it if it hasn't after 3 seconds. Ending another user's or a system process needs authorisation. |
| Performance | Processor, memory, disk and network over the last minute; each graph fills its box (until the tenth update a graph kept a square shape and left gaps at the sides of a wide box). |
| Startup | Each startup item in `system.ini`, with its state; Turn on/off changes `/config/system.ini` (with authorisation). |
| Services | Each service transom-init runs; Start, Stop and Restart (with authorisation). |

In a window narrower than 820 pixels (snapped to half a small screen, say)
the page list shows only symbols, as on Windows, and the Name and Started
by columns share what is left, cutting long text short with "…".

## Quirks and limits

Things that differ from Windows, or don't work yet:

- **Screens**: every screen is used and scaled (Settings, Display;
  `hardware.md`, Screens); the taskbar is on the main screen only (the
  others show the wallpaper). Before roadmap step 8 the desktop used
  the first screen only, at 100%.
- **No desktop icons.** The desktop shows only the wallpaper; use the
  start menu, taskbar or File Explorer.
- **Screen sharing** (R12): the picker names Flatpak apps (from their
  desktop file) but says "An app" for other programs, Jalousie among them
  (the portal tells it no name for them), and the taskbar's sign then
  names only the screen. One screen or window per share (an app asking
  for several gets the first chosen); minimised windows aren't offered;
  web pages in Jalousie can share whole screens only (Chromium asks for
  screens).
  Windows programs in bottles can't share the screen (Wine has no way to
  the portal): use the web version in Jalousie or the Linux app. The
  pointer is drawn into a share, or left out, as the app asks; apps asking
  for it as separate data get it drawn in. Screen recording to a file
  isn't there yet.
- **Screenshots** (R12): the pointer in a picture is the cursor theme's
  arrow (or whichever cursor shape the desktop drew), not a program's own
  pointer picture. Apps get screenshots only through the Screenshot
  portal, on the same snip view with their name on its bar: an app
  asking for a quiet ("non-interactive") screenshot is shown it too.
- **File Explorer's tree** opens down to the folder shown and, from R12,
  closes what it opened that way when the list goes elsewhere, as
  Windows 11 does; folders opened with their arrow stay open (until then
  every folder it opened stayed open). A folder opened with its arrow
  inside one the tree opened by itself is hidden when that one closes,
  and shows open again with it. C:'s arrow shows its three folders
  (Users, Programs, Config): C: is Transom's view of them, not one folder,
  so nothing can be dropped or pasted on C: itself. Test: `explorer-tree`.
- **The busy pointer** shows for programs started by the desktop itself
  and, from R13, for files and programs opened from File Explorer (or
  `transom-open`): until the program's first window appears, up to 45
  seconds for a Windows program (its first start after an update, while
  its bottle is refreshed, takes about 5) and 10 for others. Not for
  programs started from Terminal or by another program; over Windows
  programs it keeps their own pointer. A program that opens no window (or
  finds one of its windows already open) shows it for the full time (7
  seconds from the start menu). Tests: `desktop-busy-pointer`,
  `desktop-busy-open`.
- **BitLocker drives open read-only** (R12): files can be read and copied
  off, not changed; to write to one, use Windows. A drive Windows
  encrypted with the computer's TPM chip alone (device encryption, the
  usual case on laptops sold with Windows) has no password: it needs its
  recovery key. Drives that unlock with a smart card or a startup key on
  a USB stick need the recovery key too. Wrong passwords aren't limited
  beyond the time cryptsetup takes to check each one. Eject (right-click
  the drive in This PC, or `transom eject E`) locks an internal drive
  again, and switches a USB drive off as usual.
- **A copy can't be paused**, only cancelled, and it shows no list of the
  files skipped when names clashed.
- **ntfsck doesn't replay an NTFS drive's journal**: a drive Windows left
  half-closed (fast start-up, hibernation, a crash under Windows) may
  still need Windows' chkdsk; the result says so when problems remain.
  ntfsck is newer than chkdsk: copy off what matters before repairing a
  drive with many problems.
- **Photos re-compresses a JPEG it saves**, rotated or not (at the
  quality chosen), and keeps no camera details (EXIF) in what it saves;
  an edited animated GIF keeps only its first picture and is saved as a
  PNG. HEIC (iPhone) pictures aren't read (patents); TIFF and RAW aren't
  either. Fitted, a picture is never shown larger than its own size.
- **Skip identical files is not Windows' *Skip***: Windows leaves every
  file whose name is already there, even a half-copied one. Transom
  compares size and date (to 2 seconds, FAT's precision) and copies over
  the ones that differ, including a newer file of the same name at the
  destination. A folder where a file goes (or the reverse, for Skip and
  Replace) isn't replaced: that item is listed as a problem.
- **Dragging between windows and programs** (R12; before, only inside
  one File Explorer window): files dragged out of a File Explorer window
  go to another File Explorer window (a folder in its list or navigation
  pane, a file there or the empty part of its list: the folder shown) or
  to another Wayland program that takes files (`text/uri-list`), and File
  Explorer takes files dragged in from such programs. Limits, against
  Windows:
  - **Not to or from X11 programs**: Windows programs in bottles,
    Jalousie and other X11 programs neither take files dragged from File
    Explorer nor give theirs (the compositor has no bridge between
    Wayland's drag and drop and X11's XDND, which smithay doesn't offer;
    a large piece of work). Use copy and paste, or the program's own Open
    dialog.
  - **Ctrl and Shift count only inside one window**: once a drag has left
    its window, a drop moves within a drive and copies to another, as
    Windows does without keys; holding Ctrl or Shift doesn't change it
    (the keyboard stays with the window the drag came from).
  - **Nothing dragged out of a window shows under the pointer** (no
    picture or name of the files, only the pointer), and the drop's target
    is highlighted only once the pointer is over a File Explorer window.
  - **The Recycle Bin takes only drags from its own window**, and nothing
    can be dropped on the desktop (there are no desktop icons).
  - **Esc doesn't cancel a drag** (the compositor holds it until the button
    is let go): let go somewhere nothing can be dropped (the taskbar, the
    title bar) instead. Until R12, Esc cancelled a drag inside the window.
  - Pressing on a window behind another brings it to the front first, so
    a drag can't start in a window that is partly covered and end on the
    window covering it (as on Windows).
  - Drives in This PC can't be dragged. Inside one window the label
    changes with Ctrl or Shift when the pointer next moves or the key is
    pressed, not when it is let go.
  Test: `explorer-drag-windows` (with `wl-dnd`, a Wayland test program).
- **Moving a folder onto one of the same name on the same drive** copies
  and then deletes, so it takes as long as a copy (other moves on one
  drive are instant).
- **When a desktop ends**, its messages stay in
  `/run/user/UID/desktop.old.log` (the new desktop writes `desktop.log`),
  so the reason it ended can be read afterwards.
- **The session's log is kept to about 4 MB** (it is in memory): every
  five minutes, a `desktop.log` past that is moved to `desktop.old.log` and
  starts again with a line saying so, so a session that ran for months
  shows only its latest messages there. Clicks aren't logged, and nor are
  windows' titles (a browser's is the page's): the log says "(title not
  logged)" and names the program; `RUST_LOG=debug` (or
  `transom_compositor::titles=debug`) brings both back.
- **Pictures always fill the screen** (cropped to fit,
  no "fit", "tile" or "centre"). A slideshow shows its folder's pictures
  in name order, not shuffled, and doesn't notice pictures added until the
  next sign-in or change. Very large pictures (tens of megapixels) take a
  moment and some memory to show.
- **The clear taskbar** shows the wallpaper through it without blurring
  it (Windows' acrylic blur would cost too much on old graphics).
- **Colour schemes are six**; any other accent can be set with
  `accent = #rrggbb`, but the wallpaper's glow then keeps the scheme's
  colours.
- **Only Transom's own icons change colour** with the scheme; other
  programs' icons (Jalousie, Windows programs) and the category colours
  of folders (Documents blue, Music red, the folder's yellow) stay as
  drawn. The sign-in screen keeps Transom's orange: it belongs to the
  computer, not to one person.
- **The accent colour is adjusted per theme by the controls.** Buttons,
  switches and text boxes keep the hue of `accent =` but use their own
  lightness: in dark mode the orange shows lighter (about #ff9a5c), in
  light mode darker (about #b04000), so it stays readable. The orange of
  the sign-in and lock screens, the secure prompt, the terminal cursor and
  the snap preview is fixed and doesn't follow `accent =`.
- **The sign-in and lock screens are always dark**, since they show
  before anyone's settings are known.
- **No snap layouts flyout** (the menu when hovering the maximise button)
  and no snap assist (offering other windows for the free half). Windows+Z
  does nothing.
- **Only the title bar's top corners are rounded**, not the whole window,
  and windows have a thin border rather than a shadow (cheaper on old
  graphics).
- **No window icons** in title bars, and the taskbar shows an app's icon
  only when the window can be matched to an installed app.
- **Taskbar thumbnails**: hovering an app shows no preview; with several
  windows, clicking cycles through them.
- **Pointers are Adwaita's** (a black arrow), not Windows' white one.
- **Tray icon menus** show their top level only (no submenus).
- **The search index** covers your user folder only, by file and folder
  name (not contents), and skips hidden files. It is built at low
  priority a minute after signing in, and refreshed when the start menu
  opens if it is over half an hour old.
- **The clock wakes the shell once a minute**; nothing else runs on a
  timer while the desktop is idle (design 9).
- **Settings** is in the start menu, quick settings (*All settings*) and
  Windows+I. What it covers: `system-ini.md`.
- **Sound, volume and Bluetooth** are in quick settings (`hardware.md`).
- **Wi-Fi networks** are chosen in quick settings (the network icon),
  enterprise and hidden ones too from R12; Settings' Wi-Fi page keeps the
  saved ones (`network.md`).
- **Sign-in screen**: only accounts in `/config/accounts.ini`, by name;
  no pictures, no PIN.
- **File Explorer**: network shares open by their path (below, Network
  drives), but the network can't be browsed for computers and shares
  (no Network view); this computer's own File sharing role is in
  `roles.md`. No preview pane. Picture thumbnails are there from the
  fifth update; dragging: above. Cut, copy and paste between File Explorer
  and other programs passes the file paths as text.
- **Recycle Bin**: only for files on the same drive as your user folder.
  Files on other drives (USB sticks) are deleted outright after asking, as
  on Windows for drives without a Recycle Bin.
- **Terminal**: one tab per window (Ctrl+Shift+N for another window), no
  mouse support for programs inside it (selection is Terminal's own), no
  ligatures.
- **Notepad** is slow with very large files (several megabytes), and
  Replace all and Time/Date can't be undone.
- **Task Manager** doesn't group processes by app, and has no GPU page.
- **Programs started by the compositor** (the shell, Run) use all the
  processor's cores for software drawing; only the compositor itself
  draws on one (see `graphics.md`).

## For developers

| Piece | Where |
|---|---|
| The shell and the core apps | `src/transom-desktop`: one program, started by its link names (`transom-shell`, `transom-explorer`, `transom-terminal`, `transom-notepad`, `transom-taskmgr`, `transom-notify`, `transom-open`, `transom-pick`), so programs open at the same time share one copy of its code in memory |
| Slint on Wayland | `src/transom-ui`: Slint's software renderer into shared memory, with xdg windows and layer-shell surfaces (smithay-client-toolkit) |
| The compositor's own views | `src/transom-compositor/src/ui` and `ui/*.slint`: title bars, sign-in and lock screens, the secure prompt, Alt+Tab |
| Shell protocols | the window list is wlr-foreign-toplevel-management; `src/transom-protocols` holds `transom_shell_v1` (Windows-key actions, sign out, lock). Both are offered only to the installed shell. |
| Drive letters | `src/transom-volumes` (the `volumes` service), `transom-config::drives` |

All the desktop programs use Slint 1.18 under its GPL-3.0-only licence, so
these programs as a whole are GPL-3.0-only; Transom's own code in them
stays GPL-3.0-or-later.
