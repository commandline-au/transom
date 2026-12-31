# Quill on Transom

Quill is Transom's scripting language: the maintainer's replacement for the
Windows Script Host (WSH, `.vbs` and `.hta`), which Transom doesn't have
(bottles.md). From the fifth update Transom has **Quill for Transom**, a
native Linux Quill, in every image: `quill` runs scripts with windows,
`qllc` runs them without (batch jobs, Quill's background tasks).

It is the same language as Windows Quill: Quill's own repository
(`D:\apps\Quill`) has its core (`Quill.Core`, the language and runtime)
shared by both, with Transom's windows drawn by Avalonia instead of
WinForms (`src/Quill.Transom`), and compiled to native programs with
.NET's NativeAOT, so no .NET runtime is installed. Transom's `quill` recipe
builds it from a pinned commit of that repository (recipes.md).

## Running scripts

- **Double-click a `.qll` file** in File Explorer: it runs. Right-click it
  for *Check for errors* (`quill --check`). `.qll` files have a script icon
  of their own (a page with a run arrow, in the colour scheme's accent).
- **From Terminal:** `quill script.qll`, `quill --check script.qll`,
  `quill script.qll --log log.txt`; `qllc script.qll` without windows.
- **The start menu's Quill** opens a small window with *Run a script ...*.

Scripts look as Transom does: light or dark and the accent colour follow
the desktop (a script's first window can still ask for `theme=light` or
`theme=dark`). A window's `icon='file'` picture is its icon.

**Windows paths in scripts keep working**, so a script written for Windows
Quill finds the same files: `C:\users\NAME\Documents\x.txt` (any user
name: a bottle's profile is `C:\users\User`) is your Documents folder,
`C:\Programs\X` is a Windows program's folder (`/apps/X`), `D:\x` is the
drive D:, and backslashes are folder separators.

The **document control** (HTML) uses Transom's own web engine, the one
Jalousie and Transom's WebView2-compatible runtime use (browser.md):
`jalousie-webview`, started once per script that has one. Files beside the
script are `https://quill.local/`, as in Windows Quill. Its **zoom bar**
(−, the text size, +; click the size for 100%) sits under it unless the
script says `nozoombar`, and the text size is remembered for each script
and control (`~/.local/share/Quill/zoom.json`), as Windows Quill remembers
it; Ctrl+wheel in the page zooms too (from the sixth update: the fifth had
no bar and forgot the size). A page doesn't take the keyboard when it
loads (as WebView2), so Enter and Esc press the window's default and
cancel buttons; click in the page to type there; click in one of the
window's boxes to type there again. Wherever the pointer rests (from the
eighth update): before it, keys typed with the pointer over the page went
to the page, which dropped them, as X11 sends keys to the window under the
pointer and the page is a window of its own (Chromium's). Transom's
XWayland now sends them to the focused window, as Windows does, and a
click in the page gives it the keyboard.

## qupid for Transom

**qupid**, Quill's editor and SQLite designer, is native on Transom too
(from the sixth update): the same program as Windows qupid, its logic shared
from Quill's repository (`src/Qupid`) and its windows Avalonia's
(`src/Qupid.Transom`), with AvaloniaEdit as the editor.

- **Opening it:** the start menu's qupid; right-click a `.qll` file, *Edit
  with qupid*; double-click a SQLite database (`.sl3`, `.sqlite`,
  `.sqlite3`, `.db3`); or `qupid FILE...` in Terminal.
- **What it has:** tabs, Quill's colours, bracket and block matching,
  errors underlined as you type, completion and call tips, the outline,
  folding, find/replace (regex), find in all tabs, go to line, toggle
  comment; F3 runs the script or the selection with Quill for Transom (each
  tab its own run, with its log, problems and background tasks); the task
  logs; and the database tabs: a sheet per table, editable, the field
  designer with its rules (written as CHECK constraints), filter and sort,
  CSV/Excel import and export, and the SQL pane.
- **Its settings** are `~/Settings/qupid.settings.json`. The first time it
  starts, Windows qupid's settings are brought over from Quill's bottle
  (recent files, open tabs, the theme and the editor's options), with their
  Windows paths turned into Transom's; it says so once.
- **Light and dark** follow the desktop (View > Theme; *Follow Transom* is
  Windows qupid's *Follow Windows*).
- **AI connections** (from the seventh update; Tools > AI connections), as
  in Windows qupid: once allowed, an AI app set up with `qupid --mcp` (the
  window copies the setup for Claude Desktop, Claude Code, VS Code, Gemini
  CLI and Codex) can check and run scripts headless (qllc), read and write
  files and read databases, only in its own folder (`~/Documents/qupid/ai`)
  and the folders listed there. qupid must be running (it is started if
  not); its requests reach it through a socket only your account can open.
- **Not in qupid for Transom:** registering file types (Transom has them
  already).
  Windows' Consolas font is Cascadia Mono here. A cell is edited by
  double-clicking it or pressing F2 (typing into a cell doesn't start
  editing it, as it does on Windows); a new row is added with *Add row*
  rather than a blank row at the end of the sheet.

## Web pages

Pages written in Quill, served by the Web role as classic ASP pages
(`<% %>`, request, response, session, server, and each site's own members
and database), with a ready-made blog and bulletin board: Quill Server
Pages, qsp.md (from the eighth update).

## Differences from Windows Quill

- **Registering file types** (`quill --register`, Quill's *Associate .qll
  files*) does nothing: Transom keeps `.qll` as Quill's itself.
- **Fonts:** Transom's (Selawik, Segoe UI's widths, and Cascadia Mono), so
  a window laid out to the pixel may differ slightly.
- **The datepicker** is Avalonia's calendar box.
- **An `editable` grid** is typed into by double-clicking a cell or pressing
  F2 (from the sixth update; Windows Quill also starts on typing).
- **The waiting box for background tasks** at the end of a script is a
  question (wait for them, or end them) rather than a list.
- **Background tasks end with their script's Quill**, also if it crashes,
  as on Windows (from the eighth update; before it they ran on). A task
  notices within half a second; programs a task opened itself stay open,
  as on Windows.
- Quill's culture-sensitive text uses the invariant culture, as Quill's
  core always has on Windows too.

## Moving from Windows Quill

Windows Quill can stay installed beside Quill for Transom, and nothing of
Transom's depends on it, so uninstalling it later breaks nothing:

1. **`.qll` belongs to Transom**, not to the bottle: a Transom program that
   claims a file type comes before a Windows program's registration
   (desktop.md, Opening files). While Windows Quill is installed, its
   actions stay in a `.qll` file's right-click menu, named as the Windows
   ones (*Run (Windows)*, *Edit with qupid (Windows)*); uninstalling it
   removes just those.
2. **Scripts keep their paths** (above).
3. **qupid is native too** (from the sixth update): start qupid for
   Transom once, so it brings over Windows qupid's settings, then
   uninstall Windows Quill from the start menu (right-click Quill,
   *Uninstall...*; bottles.md). Its right-click entries go with it.

## Scripts under application control (R13)

An organisation that follows the Essential Eight's application control
can keep Quill from running scripts nobody approved (`[scripts]` in
system.ini, Settings, Security):

| Setting | Default | Meaning |
|---|---|---|
| `mode` | `open` | `open`: any script runs. `limited`: limited accounts (`accounts.md`) run only approved scripts. `locked`: every account does (an administrator shell excepted) |
| `trusted_keys` | (none) | Public keys (64 hex digits) whose signatures are trusted |
| `approved_folders` | (none) | Folders whose scripts run unsigned: an administrator's own (people must not be able to write there; Transom doesn't check) |

An approved script is **signed by a trusted key** (its signature in
`NAME.qll.sig` beside it, over the script exactly as it is: any change
needs a new signature), or lies **unchanged in an approved folder**. IT
signs with a key of its own:

```
transom scripts keygen org.key                    org.key (secret) and org.key.pub (for trusted_keys)
transom scripts sign report.qll --key org.key     report.qll.sig
```

Quill (`quill`, `qllc`, qupid's Run, background tasks) asks
`transom scripts check` before it runs a script or a file it includes,
giving the text it is about to run (qupid's unsaved changes count: a
signed file edited in qupid isn't the signed script any more). A script
that isn't approved doesn't start: *... isn't allowed to run: scripts on
this computer must be signed by a trusted publisher or kept in a folder
an administrator approved*. **Every run checked is logged** in authd's
log: *script by NAME: PATH: allowed (signed by KEY)*, *allowed (approved
folder ...)* or *refused*. With managed mode the organisation sets
`[scripts]` for all its computers.

**Quirks and limits**

- **Quill Server Pages** (the Web role's pages) aren't checked: an
  administrator set the site up.
- **Step** (StepBench/StepHub) adopts the same rules later (R13 decision);
  until then `[scripts]` governs Quill only.
- **Only Quill's scripts**: Python, shell scripts and other interpreters
  aren't governed by `[scripts]`; for limited accounts, installed programs
  only (`accounts.md`) is what keeps their own programs and interpreters
  from running. An account that can run programs of its own could run its
  own interpreter.
- The check is Quill's own (it asks Transom): a Quill copied elsewhere and
  changed wouldn't ask; for limited accounts nothing copied runs anyway.
- Test: `quill-scripts`.

