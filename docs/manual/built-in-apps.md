# The built-in apps

These come with Transom and are in the start menu. Jalousie has [its own
chapter](browser.md), File Explorer is in [Files and drives](files.md), Snipping
Tool in [The desktop](desktop.md), and Software in [Linux apps](linux-apps.md).

## Calculator

Choose **Standard** or **Scientific** at the top, or press **Alt+1** or **Alt+2**.

- **Standard** works from left to right, as Windows' does: 2 + 3 × 4 = 20.
- **Scientific** multiplies first, so 2 + 3 × 4 = 14. It has brackets, powers,
  roots, logarithms, and sin, cos and tan. The **DEG** button changes to **RAD**
  for radians.

Type on the keyboard as you would on Windows. **Ctrl+C** copies the result, and
**Ctrl+V** types a number in. Pressing **=** again repeats the last step.

## Clock

Clock has four pages: **Alarms**, **Timers**, **Stopwatch** and **World clock**.

**Alarms.** Press **Add an alarm**, then set its time, name, days, sound and
snooze. Choose no days for an alarm that rings once. The switch beside an alarm
turns it on and off.

**Timers.** Add as many as you like, each with a name. They keep counting when
you close Clock, sign out or restart.

**Stopwatch.** **Space** starts and pauses it, **L** marks a lap, and **R** resets
it.

**World clock.** Press **Add a city** and type its name.

When an alarm or timer goes off, its sound plays and a box shows at the top of the
screen, on the lock screen too. Press **Snooze** or **Dismiss**. It stops by itself
after 5 minutes. If two are due together, the second rings once you've answered the
first.

An alarm wakes a sleeping computer that's plugged in. On battery it doesn't,
unless you turn on **Alarms wake the PC from sleep on battery too**. If the
computer sleeps more than 10 minutes past an alarm, the alarm doesn't ring, and a
notification says you missed it.

**Alarms ring only while you're signed in.** Lock the screen rather than signing
out if you're counting on one.

## Photos

Double-click a picture to open it. **‹** and **›**, or the arrow keys, go through
the others in its folder. **+** and **−** zoom, **0** fits the window, and a
double-click or **F11** fills the screen.

You can **Rotate left**, **Rotate right**, **Flip**, **Crop** and **Resize**.
**Mark up** adds arrows, text, highlighter and drawing, and can blur or black out
part of the picture.

- **Save a copy** keeps the original, and puts the new one beside it.
- **Save** replaces the original, after asking.
- **Delete** sends the picture to the Recycle Bin.
- **Set as background** puts it on your desktop.

For painting, layers or retouching, install Pinta, Krita or GIMP from the
Software app.

## Media Player

Video and music files open here. Music plays on through its folder, with the
album's cover. A video stops at its end. The previous and next buttons go through
the folder's other files.

**Subtitles** show by themselves if the subtitle file is beside the video with the
same name, such as `film.srt` or `film.en.srt`. The subtitles button chooses
others, and other sound tracks.

| Keys | What they do |
|---|---|
| Space | Play or pause |
| Left, Right | Back or forward 5 seconds; with Ctrl, 30 seconds |
| Up, Down | Volume |
| M | Mute |
| Ctrl+F, Ctrl+B | Next, previous |
| F11 or F | Full screen; Esc to leave it |
| Home | Back to the start |
| Ctrl+O | Open a file |

## Speakers

Speakers controls the Sonos speakers on your home network. You don't need a Sonos
account.

1. Choose a room on the left. If one is missing, press the **Look for speakers
   again** button above the list.
2. Play, skip, shuffle and repeat at the top. Click the bar to go to another part
   of the track.
3. Press **Rooms and volume** to set each room's own volume, or tick a room to play
   the same music there.

The tabs below are **Queue**, **Favourites**, **Playlists** and **Library**.
Choose something and press **Play now**, **Play next**, **Add to the queue** or
**Replace the queue**. A radio station has only **Play**. **Save as a playlist**
keeps the queue for later.

**Library** is your own music, from a shared folder. Add the folder once in Sonos'
app, under *Settings, Music library*. It can be this computer's Public folder: see
[Servers](servers.md).

## Scan

1. Turn the scanner on, and open **Scan**. It takes about 5 seconds to find
   scanners. If yours isn't there, press **Look again**.
2. Choose the **Source**: **Glass**, or **Document feeder** for a stack of pages.
3. Choose the **Paper size** (A4 at first; Scan remembers your choice), the
   colour, the resolution, and what to **Save as**. 300 dpi suits documents
   and photos.
4. Press **Preview** to check the page on the glass, then **Scan**.

A stack of pages becomes one PDF, or one picture per page. Scans go to your
Documents or Pictures. Which scanners work is in [Devices](devices.md).

## Notepad

Notepad edits plain text, with the menus and shortcuts you know: Find, Replace,
Go to, Word wrap and zoom. The bar along the bottom shows how the file is stored.
Notepad keeps that when it saves, so a file made on Windows stays one.

## Terminal

Terminal is for typed commands. They're Linux commands (the shell is bash), not
Windows ones. Each chapter of this manual ends with the Transom commands for its
subject, and `transom help` lists them all.

| Keys | What they do |
|---|---|
| Ctrl+C | Copies what's selected, or stops the running command if nothing is |
| Ctrl+V | Pastes |
| Right-click | Copies what's selected, or pastes |
| Shift+Page Up, Shift+Page Down, mouse wheel | Scroll back |
| Ctrl+Shift+N | Another window |

## Task Manager

Press **Ctrl+Shift+Esc**.

| Page | What it's for |
|---|---|
| **Processes** | Everything that's running, what started it, and what it uses. Select one and press **End task** to close it. If it hasn't closed after 3 seconds, it's stopped, and anything not saved is lost. |
| **Performance** | Processor, memory, disk and network over the last minute |
| **Startup** | What the computer itself starts. **Turn off** what you don't need. |
| **Services** | The same parts while they run, with **Start**, **Stop** and **Restart** |

A process in red is one Transom can't account for. It's worth finding out what it
is. Ending somebody else's process, or changing Startup or Services, needs an
administrator.

**Turn off only what you recognise.** These are parts of Transom, not the apps you
use.

## Email

Transom has no mail program of its own. Use your webmail in Jalousie, or install
Thunderbird from the Software app.

A mail address you click opens in Thunderbird once it's installed. To use your
webmail instead, open **Settings**, **Personalise**, and fill in **Mail links**
with the page that starts a message, with `%s` where the address goes. For Outlook
on the web:

```
https://outlook.office.com/mail/deeplink/compose?to=%s
```

## Quill and qupid

Quill is Transom's scripting language, for automating jobs as `.vbs` scripts did.
Double-click a `.qll` script to run it. Right-click it for **Edit with qupid** and
**Check for errors**.

qupid is its editor. It also opens and edits SQLite databases (`.sl3`, `.sqlite`,
`.sqlite3` and `.db3`), with tables you can filter, sort, import and export.

Scripts written for Quill on Windows run here, and Windows paths in them keep
working. If you have Quill for Windows installed on Transom, start qupid once to
bring its settings over. You can then uninstall it. Until you do, its own entries in
the right-click menu have *(Windows)* after their names.

## Commands

| Command | What it does |
|---|---|
| `transom-clock timers` | opens Clock at a page: `alarms`, `timers`, `stopwatch` or `world` |
| `transom-speakers "Kitchen"` | opens Speakers at a room |
| `transom-terminal -- COMMAND` | runs a command in a new Terminal window |
| `transom-terminal --dir FOLDER` | opens a Terminal window in that folder |
| `transom ps` | lists what's running, and what started it |
| `quill FILE.qll` | runs a script; `--check` looks for errors, `--log FILE` keeps a log |
| `qllc FILE.qll` | runs a script with no windows |

## Limits

- **Calculator keeps about 16 digits**, where Windows' keeps more. It has no
  history, Programmer mode, date calculation or unit converter.
- **Nothing rings while you're signed out.** You're told what you missed when you next
  sign in. Nor can an alarm wake a computer that's off or hibernating.
- **Stopwatch laps are lost** when you close Clock.
- **Alarm sounds are built in.** You can't use your own.
- **When the clocks change**: an alarm in the skipped hour rings an hour later by
  the clock, and one in the repeated hour rings the first time.
- **World clock lists about 300 places.** If yours isn't there, choose a city with
  the same time, such as Sydney for Canberra. You can't rename it.
- **Opening Clock twice gives two windows** showing the same alarms.
- **Photos can't open HEIC** (iPhone), TIFF or RAW pictures.
- **Photos saves a JPEG at the quality you choose**, so a little detail is lost even
  when you only rotate it. Camera details, such as the date taken, aren't kept.
- **Editing an animated GIF** keeps only its first picture, saved as a PNG.
- **Mark up saves as PNG only.** For other kinds of picture, the original stays.
- **A small picture isn't stretched** to fill the window. Zoom in instead.
- **Photos and Notepad can't print.** Open a picture or text in another program to
  print it.
- **Media Player has no library or playlists of your own**, and no DVD or Blu-ray
  menus. A DVD's files play one by one.
- **Subtitles show as plain text**, without their own colours or positions.
- **Full-screen 4K video can stutter** on older computers.
- **Keyboard and headset media keys don't control Media Player.**
- **With no sound device**, Media Player plays on in silence and says so.
- **Speakers can't browse Spotify, Apple Music or other services.** They only let
  Sonos' own apps in. Start the music there, or add it to Sonos Favourites, and it
  plays from here too. Some favourites open only in Sonos' app, and say so.
- **Speakers finds nothing with local network discovery off.** It's on unless
  somebody turned it off under **Settings**, **Startup**.
- **Speakers takes up to 15 seconds** to notice a change made elsewhere.
- **The first room of a Sonos group can't leave it.** Take the others out instead.
- **A long queue shows its first 500 tracks.** The speaker keeps them all.
- **The library search matches the start of a name**: an artist's, an album's or a
  track's.
- **Scan scans the paper size you choose**, from the glass's top-left corner, or
  centred in the feeder. You can't drag out an area, or set the brightness. Crop
  the picture in Photos. The preview shows the whole glass.
- **A scanned PDF is a picture of the page.** Its text can't be searched or copied.
- **Changing Scan's source can change the resolution** back to 300 dpi, if the new
  source doesn't have the one you chose.
- **Scan can't preview from the feeder**, since that would feed the page through.
- **Notepad is slow with files of several megabytes**, and can't undo **Replace
  all** or **Time/Date**.
- **Terminal has no tabs.** Programs inside it can't use the mouse, and joined-up
  code symbols (ligatures) aren't drawn.
- **Task Manager doesn't group an app's processes together**, or show the graphics
  card. In a narrow window its pages show as symbols only.
- **Apps can't be set to start when you sign in.** The Startup page is for the
  computer's own parts.
- **In qupid, double-click a cell or press F2 to edit it**; typing on it does
  nothing. Use **Add row** for a new row. The same goes for tables in Quill scripts.
- **Quill scripts may look slightly different** from Windows, since Transom's fonts
  and date box aren't the same. A script that ends with work still going asks
  whether to wait, without listing it.
