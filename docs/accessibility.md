# Accessibility (R14)

What Transom does for people who can't see the screen well or at all, who
can't use a mouse, or whose hands are unsteady, and where it falls short.
Decided with the maintainer on 2026-12-10 (roadmap, R14): Orca as the
screen reader, the Magnifier, sticky, filter and mouse keys, text and
pointer size, high contrast and keyboard-only use; not an on-screen
keyboard yet.

Everything here is in **Settings, Accessibility** (Windows+U opens it), and
is each person's own (`C:\Users\NAME\Settings\accessibility.ini`), except
the screen reader at the sign-in screen, which is the computer's
(`[accessibility]` in system.ini).

## The shortcuts

As on Windows, these work everywhere, the sign-in screen included:

| Keys | Does |
|---|---|
| Windows+Ctrl+Enter | The screen reader on or off |
| Windows+Plus, Windows+Minus | The Magnifier: zoom in, zoom out |
| Windows+Esc | The Magnifier off |
| Windows+U | Settings, Accessibility |
| Left Alt+Left Shift+Print Screen | High contrast on or off |
| Left Alt+Left Shift+Num Lock | Mouse keys on or off |
| Shift five times | Sticky keys on or off (can be switched off in Settings) |

Each change says so in a notification. The keys are by position on the
keyboard (the key right of 0 is Plus whatever the layout). Turning high
contrast or mouse keys **on** by its shortcut asks first, as Windows does
("Turn on mouse keys?": *Yes* or Enter turns it on, *No*, Esc or closing
the question leaves it off), since the keys are easily pressed by
mistake; turning them off doesn't ask. On the sign-in screen they don't
ask (no program runs there to ask with).

## The screen reader

**Orca** (GNOME's screen reader, the established one on Linux) reads out
what has the keyboard and what is under it as you move around, through
speech-dispatcher and the eSpeak NG voice. Windows+Ctrl+Enter starts and
stops it (as Narrator), or Settings, Accessibility, *Turn the screen reader
on now*; *Start the screen reader when I sign in* starts it with your
desktop. Orca's own keys and settings (voice, speed, what it reads) are
Orca's: Insert+Space opens its settings, Insert+H its help; Insert is the
"Orca key", as Narrator's Caps Lock.

**What it reads:**

- **Transom's own programs and the desktop**: the taskbar, start menu,
  quick settings, notifications, File Explorer, Settings, Notepad, Photos,
  Media Player, Task Manager and the others, and the compositor's own
  views (the sign-in and lock screens, the secure prompt, the snip bar,
  Alt+Tab). They describe themselves through Slint's accessibility
  properties; Transom puts each window on the Linux accessibility bus
  (AT-SPI) through AccessKit (`transom-a11y`, the code of Slint's own
  winit backend, which Transom's windows don't use).
- **Jalousie** and web pages, GTK and Qt programs, Flatpak apps (most
  describe themselves well).
- **Windows programs: only as far as Wine passes them on**, which for many
  programs is little or nothing (Wine's bridge to the Linux accessibility
  bus is partial). This is the screen reader's biggest limit: where a
  Windows program can't be read, a web or Linux alternative usually can.
  The Magnifier, high contrast and the keyboard features do work with
  Windows programs.

**At the sign-in screen**: Windows+Ctrl+Enter starts the screen reader
there too (with its own sound: the sign-in screen gets the computer's sound
cards while it shows), and an administrator can have it start with the
sign-in screen every time (Settings, System, *Screen reader at the sign-in
screen*; `[accessibility] sign_in_screen_reader = yes`). If it is on when
someone signs in, it stays on in their desktop, whatever their own setting.

**How it fits together**: turning it on tells the session's accessibility
bus that a screen reader is in use (`org.a11y.Status`), so programs start
describing their windows (they don't, to save work, while none is used),
then starts Orca (`transom-screen-reader on|off|toggle|status`).

## The Magnifier

Windows+Plus zooms the screen under the pointer, in steps of 100% (25%,
50% or 200% in Settings) up to 1600%; Windows+Minus zooms out and
Windows+Esc turns it off. The zoom is around the pointer, which keeps its
place on the screen: moving it moves the part you see, and nothing beyond
the screen's edges is ever shown. It is the compositor's (the whole screen
as drawn, Windows programs included), so it works everywhere.

- It follows the pointer, not the keyboard: a text caret or a focused
  button moved with the keyboard isn't followed (Windows' Magnifier can).
- Screenshots and shared screens show the screen unmagnified, as on
  Windows.
- Only full screen (Windows' docked and lens views aren't there).

## High contrast

White on black with bright colours, for programs that follow it:

- **Transom's own programs** turn dark with a bright yellow accent (Slint,
  the toolkit, offers no more than its dark scheme and an accent colour);
  some of the desktop's own colours stay as they are.
- **GTK programs** get GTK's HighContrastInverse theme, **Windows
  programs** Windows' High Contrast Black (the colours, Windows' high
  contrast flag, visual styles off), each from its next start (a bottle
  takes its theme as it starts).
- Qt programs and web pages don't follow it (a page can, with the
  browser's own forced colours, not yet set by Transom).

## Text and pointer size

**Text size** (100% to 225%) makes text bigger in Transom's programs (text
at the toolkit's standard size: some labels drawn at a fixed size don't
grow), GTK and Qt programs, and Windows programs that declare themselves
DPI-aware (the bottle's DPI, which has the main screen's scale in it too, except
for games; most current programs do). Older Windows
programs that don't are told 96 DPI and stay their size: Windows would
stretch their windows as pictures, Wine doesn't. Programs already running
keep their size until started again. For everything bigger, not only text,
use the screen's scale (Settings, Display).

**Pointer size**: normal, large or extra large (24, 48 or 72 pixels at
100% scale), at once for the compositor's pointer; programs that draw
their own pointer (most Windows programs) from their next start.

## Keyboard

- **Sticky keys**: Shift, Ctrl, Alt or the Windows key pressed alone is
  held for the next key (Ctrl, then C copies); pressed twice, it is held
  until pressed a third time. Shift five times turns sticky keys on or off.
  Transom doesn't beep when a key is held (Windows does).
- **Filter keys**: *Ignore repeated presses* (bounce keys: a key pressed
  again within 0.3, 0.5 or 1 second of letting it go is ignored) and
  *Ignore brief presses* (slow keys: a key counts only once held that
  long). Windows' shortcut (holding right Shift for 8 seconds) isn't there.
- **Keyboard-only use**: everything in Transom's own programs and the
  desktop can be reached with Tab, the arrow keys, Enter and Space, with
  the focus shown; Windows+A opens quick settings, Windows+N the
  notifications, Windows+S search, Alt+Tab the windows.

## Mouse keys

With mouse keys on and Num Lock on, the number pad moves the pointer:
1 to 9 (but 5) move it, faster the longer they are held; 5 clicks, +
double-clicks, 0 holds the button down and . lets it go (to drag); / makes
the left button the one used, - the right and * the middle. Left Alt+Left
Shift+Num Lock turns mouse keys on and off. With Num Lock off the number
pad types as usual.

## Not yet

- An on-screen keyboard (later; the roadmap has it).
- Braille displays (Orca supports them; Transom's image doesn't include
  the braille software yet).
- Live captions, voice typing, eye control.
- Colour filters (for colour blindness).

## Tests

`access-keys` (the Magnifier zooms around the pointer and Windows+Esc ends
it; high contrast and mouse keys turn on and off by their shortcuts and
are saved; the number pad moves the pointer; Shift five times turns
sticky keys on, Shift then A types a capital, and five more turn them
off; Windows+U opens Settings at Accessibility), `access-contrast` (high
contrast and text size reach a bottle as Windows' high contrast flag,
High Contrast Black's colours and the DPI, and Transom's programs),
`access-reader` (with the screen reader on, Orca runs and speaks through
speech-dispatcher, and Notepad is on the accessibility bus by its own
name, its window and File menu by theirs). Bounce and slow keys and the
sign-in screen's reader are checked by hand (`docs/testing.md`).
