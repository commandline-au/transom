# Jalousie, Transom's browser

Our own browser on Blink (design 5.5): Transom's default browser and the
source of the system web view. This page records the design as it is
agreed with the maintainer.

The name (owner, 2026-10-28) is a jalousie window: angled glass slats that
let light and air in and let you see out, while people outside can't see
in. Like Transom, it is part of a window, and it says what the browser is
for. When it was chosen, no browser or software trademark used the name
(the only registration found was for consumer goods; GitHub had a small
Android layout library and a macOS window manager of that name).

## Aims

A modern, tabbed browser that is lean above all, blocks ads and trackers
natively, keeps as little about the person as it can, and looks clean.
Loading a page a little later is acceptable; starving other Transom programs
of memory or processor time is not. Features that cost a lot are decided
one by one (the table below).

## Two builds (owner, 2026-10-27)

This is the one sub-project with separate builds for Transom and Windows.
It is designed and built for Transom first. A Windows variant comes later
as a separate project copied from this one, cut down: Windows has
Microsoft's own WebView2, so the variant needs no web view.

## Decided (2026-10-27)

| Topic | Decision |
|---|---|
| Web app framework | The browser's Chromium also serves the system web view: the WebView2-compatible runtime (design 5.5) and sites installed as apps in their own windows |
| Engine | Chromium through CEF, from the ready-made CEF builds for now. They leave out the patent-licensed H.264 and AAC codecs, so some sites' video won't play (YouTube plays) and Teams' calls have no video. Decided 2026-12-15: no own Chromium build with H.264 |
| Profiles | None. A Transom account is a browser profile: another person signs in to Transom as themselves. The browser has no way to make a profile, and no sign-in to Google or any other account |
| Gmail | An ordinary site, installable as an app once per account (`mail.google.com/mail/u/0`, `/u/1` …), each with its own window and taskbar icon; more accounts are added with Gmail's own switcher. A separate mail client may follow later |
| Cookies | Every site is forgotten by default: its cookies and storage are deleted when its last tab closes (or, as a setting, when the browser closes). A site is kept when the person says so; the browser offers when they sign in to it. Third-party cookies are always blocked |
| Consent boxes | Answered and hidden automatically: "reject all" where the box has it, accept only when the site doesn't work otherwise |
| Ads and trackers | Blocked inside the browser (Brave's open-source blocking engine with the EasyList, EasyPrivacy and uBlock Origin lists), so Chrome's extension limits (Manifest V3) don't apply |
| Stealth defaults | Tracking parameters (utm_, fbclid, gclid …) stripped from links; Global Privacy Control sent; WebRTC doesn't reveal local addresses; no telemetry and no Google services; search suggestions off |
| Password vault | Unlocked by signing in to Transom; showing, copying or exporting a password asks for the Transom password again on the secure prompt (once covers showing and copying for 5 minutes; exporting always asks). Filled only on the exact site it belongs to, and only when the person picks the login from the list under the name or password box, never on load. After a sign-in, the vault key offers Save or Never for the site. Its key is protected by the Transom password alone: if an administrator resets a forgotten password, the saved passwords are lost (no one, administrator included, can read them). Imports Chrome's CSV export (and Edge's, Firefox's and Bitwarden's); a password generator (details owner, 2026-11-18) |
| Staying lean | A restored session loads only the visible tab. Background tabs freeze after a few minutes (sound and calls excepted) and are unloaded when Transom runs low on memory. The browser runs under its own memory limit, so it is squeezed before other programs. Nothing runs after the last window closes; nothing is preloaded |
| Search | Brave Search by default (it has its own index), changeable in settings; no choice screen. Searches from the address bar are sent without cookies, so a kept Google sign-in (Gmail) doesn't tie searches to the account. Keywords (`g`, `d`, `w` …) send a single search to another engine |
| Updates | The browser is a separately signed part beside the system image, verified as the non-free firmware pack is, so Chromium's security fixes (every week or two) don't wait for a system update. They install by themselves, without an administrator's approval: they are ours and signed, and waiting is the bigger risk. A new version takes over when the browser next starts; the menu shows when one is waiting |
| History | Kept for 90 days for every site, kept or forgotten (the address bar completes from it); the private window leaves none |
| New tab page | A search box and tiles of bookmarks or most-visited sites; nothing loaded from the internet, no news or feeds |
| Bookmarks | Added with the star in the address bar and shown on the new tab page. The bookmarks bar is hidden by default and can be switched on |
| Downloads | Go to the Downloads folder. A downloaded `.exe` or `.msi` can be installed in a bottle straight from the browser (the usual install prompt follows) |
| Look | Tabs share the title bar's row. One toolbar row below: back, forward, reload, the address bar, then the shield, the vault key, downloads and the menu. Tabs keep a readable minimum width; past it the tab row scrolls, and a tab list with search shows them all. System, light or dark theme as in SASFlat and Quill, dark by default in Transom's colours. Web pages aren't darkened |

## Costly features

| Feature | Cost | Decision |
|---|---|---|
| Site isolation | A process per site: more memory, a strong security wall | On |
| Widevine (Netflix and the like) | Google's closed component, downloaded from Google | Later |
| Safe Browsing | Google's lists | Not Google's: from R12, free phishing and malware lists downloaded whole by Transom and checked in the browser (`security.md`, 5; "Dangerous sites" below) |
| Reader mode | Small | Yes (done 2026-11-26, below) |
| Chrome extensions | CEF supports them only partly | Not in the first version |
| Translation | Google's service, or offline models per language pair | Later |
| Sync between devices | Needs a server | Later |
| Spell check, PDF viewer | Small, built into Chromium | Yes |
| Tor windows | Tor runs while one is open | Later |

## Limits

- Websites still see the person's IP address; there is no built-in VPN or
  Tor.
- Protection against fingerprinting is only what Chromium itself does,
  until we compile Chromium ourselves.
- Consent boxes come back on each visit to a forgotten site (answered
  without being shown).

## Build steps (agreed 2026-10-28)

Written in Rust, like Transom, through the Tauri project's CEF bindings
(the `cef` crate, released for each CEF version); the code that talks to
CEF is kept thin, so the bindings could be replaced. Chromium draws through
X11, so Jalousie runs through XWayland as bottles do, until CEF supports
Wayland. Each step is tested with VM tests in Transom's test runner against
local test pages (no internet needed).

| # | Step | Done when |
|---|---|---|
| J1 | **Skeleton.** The repository; the pinned CEF build fetched with a checksum, stripped and trimmed to Transom's languages; Transom recipes for the libraries it needs that Transom lacks (NSS and NSPR, ATK and AT-SPI, cairo, pango, harfbuzz, fribidi, libXdamage); one window showing one page; Chromium's sandbox without its setuid helper (user namespaces and seccomp) | A VM test opens a local page and checks its colour; the renderer runs sandboxed; memory and disc use are measured, the baseline for J4's budget |
| J2 | **The window.** Tabs and toolbar as agreed (tab minimum width, scrolling, tab list with search), keyboard shortcuts, Transom's theme, the new tab page, downloads, PDF viewer, spell check | A VM test drives the tabs by keyboard and mouse; screenshots in both themes |
| J3 | **Sessions.** Restore loading only the visible tab, history with address-bar completion, bookmarks, Brave Search with keywords and cookie-free searches, the private window | After a restart, tabs are back and one page is loaded; a search sends no cookies |
| J4 | **Lean.** Background tabs frozen, unloaded under memory pressure; Transom runs it under its own memory limit; nothing after the last window; no preloading | The memory budget (set from J1) holds with a test set of tabs; under pressure tabs are unloaded and other programs keep running |
| WebView2 | **The WebView2-compatible runtime** (design 5.5), brought forward so SASFlat Studio and Quill's `document` control run sooner (owner, 2026-10-28) | SASFlat Studio and Quill's `document` control work in bottles |
| J5 | **Ad and tracker blocking**, the shield, tracking parameters, GPC, WebRTC | A local test site's ads and trackers are blocked and the page still works |
| J6 | **Cookies and consent boxes** | A forgotten site's cookies go with its last tab; a kept site's survive a restart; a sample consent box is rejected unseen |
| J7 | **Password vault**, with a sign-in keyring in Transom's authd | Saves and fills a login; imports a Chrome CSV; showing a password needs the secure prompt |
| J8 | **Part of Transom.** Sites as apps, default browser (also for Windows programs' links), install in a bottle, the signed update pack (moved to roadmap step 14, 2026-11-14) | Apps install and open their account; a bottled program's link opens Jalousie; a new pack is used on the next start and a tampered one refused |
| J9 | **The camera and microphone** (added 2026-12-01, the maintainer's go-ahead): Jalousie's own Allow / Block question, answers remembered per site, Chromium's devices reached in Transom | Allow gives a page live tracks from the real devices, Block NotAllowedError; a remembered answer isn't asked again; private windows save nothing |

Costs accepted (owner, 2026-10-28): about 120 MB more on the disc, about
330 MB installed, and a download of about 100 MB for each Chromium update
(every week or two). Measured from CEF 156: the engine library is 1.48 GB
as shipped (with debug data), 277 MB stripped, about 80 MB compressed; its
resources are 86 MB, 50 MB of them translations.

### J1, done 2026-10-29

Jalousie 736e3d4 opens one page in one maximised window, titled from the
page, and its page processes run in Chromium's sandbox (seccomp, and their
own user, PID and network namespaces) with no setuid helper. Its data and
log are in `~/.local/share/jalousie`. Transom gained recipes for libXdamage,
fribidi, harfbuzz, cairo, pango, AT-SPI (with ATK), NSPR, NSS and SQLite
(NSS's build would otherwise install its own copy of SQLite's library). The
live disc grew from 1275 to 1472 MB. Test: `jalousie-basic`.

Measured on the live disc in a VM with a blank green page (the baseline for
J4's budget):

| Process | Memory (PSS) |
|---|---|
| Browser | 98 MB |
| GPU (forked from the unsandboxed zygote) | 74 MB |
| Network service (not sandboxed, as on any Linux Chromium) | 36 MB |
| Three sandboxed processes forked from the zygote | 50, 31 and 11 MB |
| The zygotes themselves | 21, 16 and 4 MB |
| **Total, 9 processes** | **345 MB** |

An earlier run had 7 processes and 227 MB: Chromium starts some processes
later or not at all depending on timing, and processes forked from the
zygote keep its command line, so which sandboxed process is the page's
isn't told apart yet (J4 sorts that out, and turns off any spare one).
Installed, it takes 183 MB of the system image (compressed); the package
is 112 MB.

Quirks found in J1:

- From the live disc, the first start reads the 277 MB engine library off
  the disc, so it waits for the disc's speed; later starts use the copy in
  memory while there is room. (In the test VM that read takes half a
  minute or more; see testing.md.)
- Its log has harmless errors: D-Bus (the Transom session has no session
  bus yet), a GLib GSettings warning (no schemas installed), and a GPU
  message `Failed to send GpuControl.CreateCommandBuffer` that comes once
  at start; the page draws.
- The taskbar shows a generic icon for it (J2 adds its own).

### J2, done 2026-10-29

The window, as agreed in "Look" above. Tabs share the title bar's row
(Jalousie draws it, with Transom's caption buttons); they are 240 px wide,
shrink to 148 px, and past that the row scrolls (wheel, arrows), with the
tab list to find any of them. One toolbar row: back, forward, reload, the
address bar, downloads and the menu (the shield and the vault key come
with J5 and J7). Transom's theme: Jalousie's own setting (Transom, light or
dark, in `~/Settings/jalousie.ini`) follows Transom's `desktop.ini` at once,
with Transom's accent. The new tab page, downloads into Downloads,
Chromium's PDF viewer and print preview, spell check, keyboard shortcuts,
and `jalousie URL` opening a tab in the running browser. The shortcuts and
how it is built are in Jalousie's README. Test: `jalousie-window`.

Jalousie's own pages (new tab, history, bookmarks, passwords) and its logo
take Transom's accent too (the colour scheme). **Websites** (the menu's row
under Theme; `websites =` in `jalousie.ini`): *As designed* (the default)
tells every page the person prefers light, so sites appear as they are
designed; *Dark mode* tells them the theme's own, so sites with a dark
design of their own use it when the theme is dark. Jalousie never darkens
pages itself. (The maintainer found sites' half-done dark designs hard to read,
2026-11-21.) Test: `jalousie-websites`.

Transom gained, for it: `transom-open` (open a file as File Explorer does)
and `transom-pick` (its Open and Save as dialog for other programs), both
in `desktop.md`; minimising for X11 windows that draw their own title bar,
which are then told they're hidden (`graphics.md`); and `mclick` in the
test runner.

The tab row and toolbar are a page of Jalousie's own in a small view
across the top of the window, in a renderer process of its own; menus,
the tab list and the downloads panel are a page laid over the window, in
the same process. With one blank page, `jalousie-basic` now measures
352 MB in 10 processes (J1: 345 MB in 9); runs differ by tens of MB, so
the controls' share isn't told apart yet (J4 measures each process).

Quirks found in J2:

- **The tab list is searched from the address bar**, which says "Search
  the open tabs" while the list is open. Chromium's pages laid over a
  window (the list is one) can't take the keyboard, so the keyboard stays
  in the toolbar; for the same reason the find bar is in the toolbar, where
  it shortens the address bar while it is open.
- **Spell check marks a text box's words once you type in it or click
  into it**, not words already there when the page loads (Chromium's way).
- **A page's file chooser is Transom's Open dialog**, which picks one file
  at a time and no folders: pages that take several files at once get one
  (repeat for more), and folder uploads are cancelled.
- **Each download is asked about first** (since 2026-12-30, the
  maintainer's wish after the M4700's soak: as Chrome does), at the top of
  the downloads panel, which opens by itself: the file's name, size and
  site, with *Save* (chosen: Enter saves, into Downloads, as
  `name (1).ext` if the name is taken), *Save as…* (Transom's dialog) and
  *Cancel*. Esc or a click elsewhere puts the question aside: it waits in
  the panel (the downloads button is marked; its count is of those going
  and those waiting) until answered, and the
  download waits with it. Settings, Downloads, "Ask before each download"
  (`ask_downloads = no`) saves without asking, as before. A notification
  tells when one is done.
- **A link to a file that opens a new tab**: the blank tab goes once the
  question is answered, as in Chrome, and the tab whose link opened it is
  chosen again (any tab opened from a link goes back to its opener when it
  closes, unless it was left for another tab meanwhile). Behind the scenes its page is kept,
  hidden, until the download ends: CEF tells a download's progress only
  through the page it came from. For the same reason a page with a download
  is never frozen or unloaded, and closing its tab keeps the page for the
  download (but closing the window, or its last tab, ends its downloads'
  progress in the panel; Chrome asks first there, Jalousie doesn't yet).
  Before 2026-12-30 the blank tab stayed, and once unloaded (below) its
  download stopped being told: the panel stalled and Cancel did nothing.
- **Links that open a new tab** (`target=_blank`, middle-click) lose their
  link back to the page that opened them (`window.opener`). Pages' own
  pop-up windows (`window.open` with a size, as sign-in pages use) keep it,
  and are ordinary windows with Transom's title bar.
- **Printing is Chromium's print preview**, with its own look (light or
  dark as the theme); printers come from CUPS under "See more", and Save
  as PDF.
- **Tabs can't be dragged out into a window of their own**, and there are
  no pinned tabs or tab groups.
- **The window's size isn't remembered**: it opens maximised (J3 restores
  the session).

The address bar has the keys at once (2026-12-02): after Ctrl+T, Ctrl+L,
Alt+D or F6 (and in a new window), the address box gets the keyboard when
the toolbar's page has run its script, a moment later; keys typed in
between are held by Jalousie and given to the box in order once the page
says it has the keyboard, as Chrome's address bar takes them at once.
Before, the first letters could go to the toolbar's page around the box
and be lost, so an address became a search (`jalousie-cookies` failed now
and then). Test: `jalousie-typing`. The find bar does the same after
Ctrl+F (R12 engine work, 2026-12-03): before, a word typed at once could
lose its first letters, or not reach the box at all; the page now says
when the find box has the keyboard (`find-ready`, with the number of the
ask, so a late answer to an earlier one releases nothing). Test:
`jalousie-find`.

A page that can't be loaded has its own address over Chromium's error page
(2026-12-19). Before, the bar kept the address and padlock of the page
before: CEF tells no address for a load that failed (`on_address_change`
is for pages that loaded), so it is taken from `on_load_error`. Test:
`jalousie-failed-load`.

- **Keys held for the address bar or the find bar wait at most 2
  seconds**: if the toolbar's page doesn't answer by then (a computer so
  busy its page can't run), they are given anyway and the first of them
  can still miss the box. Held keys normally wait a few milliseconds, too
  short to see.

A `jalousie URL` while Jalousie runs (a PDF or web page opened from File
Explorer, a link from another program) opens as a new tab in the window
last used, which doesn't come forward (the maintainer's choice, 2026-12-02:
several files can be opened, then Jalousie gone to). If that window isn't
the active one, it asks for attention (the X11 urgency hint) and its
taskbar button turns amber until it is activated (`desktop.md`, The
taskbar). Test: `desktop-attention`.

### J3, done 2026-10-30

Sessions, as agreed in "Decided" above. Jalousie starts with the last
session's windows and tabs; only each window's chosen tab loads its page,
the others when first chosen. History is kept 90 days (private windows
leave none), with a History page (Ctrl+H) to search it and forget pages.
Bookmarks are added with the star (Ctrl+D), shown as the new tab page's
tiles (the most visited sites when there are none) and on the bookmarks
bar when it is on (Ctrl+Shift+B, off by default), and listed on a
Bookmarks page to rename or remove. The address bar suggests from both as
you type. Brave Search is the default engine, with others (or any address
with `%s`) chosen in `jalousie.ini`, and keywords (`g`, `d`, `b`, `w`, `y`,
`m`, and one's own) send one search elsewhere. Searches from the address
bar and the new tab page are sent without cookies. Chromium's own pages
open from the address bar (`chrome://webrtc-internals`, `chrome://gpu`,
`chrome://media-internals`; before R16, typed, they were a search). The private window
(Ctrl+Shift+N) has cookies of its own, in memory. Settings and shortcuts
are in Jalousie's README. Test: `jalousie-sessions`.

Quirks found in J3:

- **A restored tab comes back with its address only**: its back and
  forward history is gone, and a page that was half filled in starts
  empty.
- **Windows open maximised** after a restart, not at their old size, and
  private windows aren't restored.
- **The address bar doesn't complete as you type** (no grey rest of the
  address); suggestions are a list under it, and Enter goes to what was
  typed unless one is chosen with the arrow keys.
- **A search stays cookie-free while the tab stays on the search
  engine's site**: its own pages, and searches typed into its own box,
  send no cookies either, so settings kept in its cookies (Google's safe
  search, say) don't apply. Going to a result, or typing an address, ends
  it.
- **Bookmarks are one list**, in the order added, with no folders, and
  there is no import from other browsers yet.
- **Private windows** share one set of cookies while any is open. What
  they download stays in Downloads, and a bookmark added in one is kept.
- **Clearing the history** forgets the pages visited, not cookies or the
  cache (J6 is about cookies).

### J4, done 2026-10-30

Lean, as agreed in "Staying lean" above. A tab out of sight for five
minutes is frozen (Chromium's page lifecycle: its scripts and timers stop
until it is shown), except while it plays sound or video or uses the
camera or microphone. When the kernel reports memory pressure
(`/proc/pressure/memory`), the background tabs out of sight the longest are
unloaded, and load again when chosen. Since 2026-11-18 (the maintainer: games
and media load large files fast, and Jalousie must give memory back
first) it reacts at the first reclaim stalls (20 ms in two seconds, was
100 ms), unloads every background tab at once when less than a tenth of
the memory is left (three otherwise), and looks again every half second
while less than a fifth is left. A program taking memory faster than the
kernel can report pressure (a gigabyte in a second on a 2 GB computer)
still outruns it: the kernel then ends page processes, and sometimes the
program, itself. Jalousie's page
processes have the highest out-of-memory score (1000; Chromium's own is
300), so if memory still runs out the kernel ends one of them rather than
another program. Nothing is fetched ahead of time, no spare process is
kept, no pages are kept in memory for Back, and nothing runs after the
last window closes. Test: `jalousie-lean`.

Fixed 2026-12-02: a tab opened into a window that was already open (Ctrl+T,
a link opening a tab, or a second `jalousie URL`, the path links from other
programs take) was never frozen. Its page's browser is made as its view
joins the open window, before the tab was in the window's list, so the
listener for the tab's "is it playing?" check was dropped and the check
never answered; tabs of a new window (the first start) were made before the
window and froze. Tests: `jalousie-media` (a tab from a second `jalousie
URL` and one from Ctrl+T), `jalousie-lean`.

Fixed 2026-12-19: memory running out could leave the window blank, toolbar
and all, until Jalousie was restarted. The high score went to every process
two or more below the browser; that took in the one that starts the pages
(Chromium's zygote proper, a child of the sandboxed zygote that is only
the first process of its namespace) and the one that draws. With the first
gone nothing could load again. Only the pages have it now. The window's own pages
(the toolbar, the menus, the link address) are page processes too, which
nothing from outside tells apart, so they can still be ended: they load
again half a second later, as the tab in sight does, and the page that had
the keyboard gets it back (CEF said it still had it, but no key reached
anything until a click). Test: `jalousie-recovers`.

The memory budget, set from J1's measure: one page within 345 MB, and 20
MB for each further ordinary tab (525 MB for ten; measured 480 MB in the
test VM). Each tab has a process of its own: with one per site (Chromium's
`--process-per-site`) ten tabs took 393 MB, but a site's tabs then share
one process, which can't give memory back a tab at a time and which the
kernel, short of memory, ends along with all of them.

Jalousie's memory limit (done 2026-11-18, once Transom's sessions could
give programs limits of their own, docs/system-ini.md): the browser process
puts itself, before Chromium starts its other processes, in a cgroup of its
own in the person's session (`session-NAME/app-jalousie`) and sets a soft
limit there (`memory.high`): above it the kernel slows Jalousie and takes
back its memory first. Jalousie watches that cgroup's memory pressure as
well as the computer's, so it unloads tabs as it nears its limit, before
other programs are short at all. The limit is `memory_limit` in
`jalousie.ini`: a share (`40%`), a size (`1500M`) or `none`; by default 40%
of the computer's memory and never less than 1 GB (my choice, for the
maintainer's "as lean as possible": a 2 GB computer gives it 1 GB, a 16 GB one
6.4 GB). Outside a Transom session (an SSH shell) there is no limit.

What counts against the limit is the cgroup's memory less the file cache
the kernel can drop at once (`memory.stat`'s `inactive_file`), since
2026-12-30. Before, it was `memory.current`, which counts the pages of the
files Jalousie writes and reads: on the M4700, large video downloads put
12 GB of file cache in it, Jalousie (under 1 GB itself) counted itself at
13.2 GB of a 12.5 GB limit and unloaded its background tabs every three
seconds. Pressure in its own cgroup while less than 60% of the limit is
really used (the kernel taking back such cache) unloads nothing either.

Quirks found in J4:

- **Near its memory limit, Jalousie slows down** as the kernel takes back
  its memory, until it has unloaded enough tabs; a single page bigger than
  the limit stays slow. Raise `memory_limit` (or set `none`) for such
  pages.
- **A frozen tab is a few seconds behind when shown**: messages, chats
  and timers catch up then. Pages that must keep running out of sight (a
  web chat that should ring) should be kept in sight or in a window of
  their own.
- **A player inside another site's frame** (an embedded YouTube video) isn't
  seen as playing, and its tab can be frozen, which stops the sound until
  the tab is shown.
- **Tabs in a minimised window aren't frozen** (each is still its window's
  chosen tab).
- **An unloaded tab starts again when chosen**: what was typed in it, and
  where it was scrolled to, are gone, as after a restart.
- **Back loads the page again** (no pages are kept in memory for it), and
  a new site's first page waits for its process to start.
- **When memory runs out faster than tabs can be unloaded** (a program
  taking a gigabyte at once), the kernel ends a background tab's process
  itself (Transom's thrashing guard, 2026-11-18) rather than the computer
  freezing: Jalousie treats that tab as unloaded, and it loads again when
  chosen, as above. With no tab left to end, it ends the program using the
  most memory. (Until 2026-12-19 the guard was too quick, and could end a
  program that would have fitted: `roadmap.md`, R17's faults.)

### The WebView2-compatible runtime (designed 2026-10-30, done 2026-11-14)

**What the first programs use.** SASFlat Studio (`StudioForm.cs`) and
Quill's `document` control (`DocumentView.cs`), both on the WebView2 SDK
1.0.4258.31 through its WinForms control: `CoreWebView2Environment.CreateAsync`
and `EnsureCoreWebView2Async`; `Settings` (`AreDevToolsEnabled`,
`IsStatusBarEnabled`, `IsZoomControlEnabled`,
`AreDefaultContextMenusEnabled`); `NewWindowRequested`;
`WebMessageReceived` and `PostWebMessageAsJson` (the page's
`chrome.webview`). SASFlat Studio also uses `Navigate`, `DocumentTitle` and
`DocumentTitleChanged`, and `WebResourceRequested` with
`AddWebResourceRequestedFilter` and its own responses; Quill uses
`NavigateToString`, `ExecuteScriptAsync`, `SetVirtualHostNameToFolderMapping`,
`NavigationStarting`, `NavigationCompleted` and `ZoomFactor`. The runtime
starts with these, plus whatever the WinForms control itself calls, and
grows gap by gap (design 5.5).

**How programs find it.** Every WebView2 program carries Microsoft's
loader (`WebView2Loader.dll`, or the same code linked in). Unless
`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` or a policy key names a folder, it
reads the value `EBWebView` of
`HKLM\Software\Microsoft\EdgeUpdate\ClientState\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}`
(the stable channel, read in the 32-bit view, `Software\WOW6432Node\...`,
where Microsoft's runtime registers; Transom writes both views): a
folder whose last part is the runtime's version.
It loads `EBWebView\x64\EmbeddedBrowserWebView.dll` (`x86` for 32-bit
programs) from that folder and calls its undocumented export
`CreateWebViewEnvironmentWithOptionsInternal(checkRunning, runtimeType,
userDataFolder, options, handler)`; the version programs are told is the
DLL's `ProductVersion`. (Read from OpenWebView2Loader, an open
reimplementation of the loader, and checked against the strings in the
1.0.4258.31 loader, which also knows a newer export,
`CreateSharedWebViewEnvironmentInternal`.) The SDK (its header and the
loader) is under a BSD-style licence, so the recipes fetch its NuGet
package and the tests can use Microsoft's own loader. So Transom provides that registry value and
DLL in every bottle, in the folder where Microsoft's runtime would be
(`C:\Program Files (x86)\Microsoft\EdgeWebView\Application\<version>`),
with Chromium's own version (from the browser project's CEF), and no
program can tell it from the real one by where it looks.

**Its parts.**
- **`EmbeddedBrowserWebView.dll`**, a Windows DLL in C++ (built with
  mingw-w64 against the pinned SDK's `WebView2.h`, so its COM interfaces
  match exactly): the environment, controller and web view objects. It
  keeps no page state of its own; every call becomes a message to the
  engine, and every event comes back as one.
- **`jalousie-webview`**, a Linux program from the browser project (Rust,
  on the same `cef` crate and CEF build as Jalousie): the engine. The DLL
  starts one for each environment (user data folder), and they exchange a
  line of JSON for each call or event. Not over the engine's standard
  input and output (the spike, below), and not a Unix socket (this Wine's
  Winsock has no `AF_UNIX`): two FIFOs, which the engine makes in a folder
  the DLL names (`EBWebView\channel-<process>` in the data folder), and
  which the DLL opens through Wine as files once the engine has written a
  file `ready`. The engine holds its writing end open for reading too, so
  the DLL sees the end of the file only when the engine has ended; the
  engine sees the program end as its FIFO hanging up, closes its pages and
  ends: at most 8 seconds later, whether or not every page has reported
  itself closed (until the third update it waited for them; after a Quill
  run on the Dell M4700 one never did, so the engine and its bottle stayed
  until the computer was restarted). A page the program closed while it was
  still being made is closed as soon as it exists. The folder is emptied
  once both ends are open.
  The page's window is Chromium's own X11 window, made a child of the
  program's window (Wine's X11 window for the controller's parent, found
  from the window property Wine keeps), and moved with the controller's
  bounds (sent as screen coordinates, which the engine translates into
  that window); Chromium handles its own keyboard and mouse there.
- **The page side**: a script added to every document gives it
  `chrome.webview` (`postMessage`, `addEventListener('message')`);
  messages go to the program through the engine. Intercepted requests
  (`WebResourceRequested`) are asked of the program and waited for; a
  mapped virtual host is served by the engine from the folder's Linux path.

**Its security** (design 5.5). The engine is started from inside the
program's bottle, so it runs in the bottle's sandbox: the same folders,
the same network permission, the same seccomp and Landlock limits.
Chromium's own sandbox can't run inside it: bottles refuse user
namespaces (the spike), so the engine runs Chromium with `--no-sandbox`
and the bottle's sandbox is the only one (the maintainer's choice, 2026-11-13,
over running the engine outside the bottle or letting bottles make user
namespaces). A page that broke out of its renderer would have what the
program has (its folders, its network permission), not the person's
whole account; Jalousie itself, outside bottles, keeps Chromium's
sandbox. Each program's web data stays in the user data folder it
chooses, in the person's layer. `chrome.webview` messages carry the
page's origin, as Edge's do, and `AddHostObjectToScript` is left out until
a program needs it.

**Not in the first version** (each is refused as Microsoft's runtime
refuses an unknown interface, and written to the log): the printing and
download interfaces (a page's own printing and downloads work, W4),
DevTools, the status bar and context menus Edge draws (Chromium's own
context menu shows instead), 32-bit programs (the `x86` DLL comes when one
needs it), and the WebView2 interfaces neither program uses.

**The spike (2026-10-30, `wintest unix`).** A program in a bottle starts
a Linux program with CreateProcess on its `\\?\unix\` path: Wine forks
and runs it, detached (the program is told it ended at once, exit code
0). The Linux program's standard input and output are the program's only
when the program has a console (a GUI program, such as SASFlat Studio or
Quill, gives it `/dev/null`); its standard error is always Wine's own.
User namespaces are refused in the bottle (`unshare -U` fails), so
Chromium's sandbox can't start there.

**Steps.** W1: a spike (a program in a bottle starts a Linux program that
draws in its window), then the DLL found by Microsoft's loader, an
environment and controller made, and a page shown by `Navigate`. W2: the
messages, scripts, title and navigation events, `NavigateToString`, zoom
(Quill's `document` control). W3: intercepted requests and virtual host
mapping (SASFlat Studio). W4: both programs in VM tests, the quirks
documented.

**Status (2026-11-14): done.** W1, W2 and W3 each have their VM test
(`webview-basic`, `webview-pages`, `webview-requests`, through `wv2test`
and Microsoft's own loader). W4: SASFlat Studio and Quill's `document`
control work in bottles, in the manual test `manual/webview-apps` (the
programs' own builds on a disk of its own, as step 9's were). In Quill, a
script's HTML shows, its links reach the script, which reads the page
back, the zoom keys work and the script sees the zoom, and the print
preview opens. SASFlat Studio comes up whole (editor, files, libraries,
all served through intercepted requests), runs a program with its log and
results, saves the results as HTML in Downloads and opens its results
window. W4 also brought downloads, the zoom keys, `CanGoBack` and
`CanGoForward`, and printing (below).

**Found while bringing it up (2026-11-13 and 14).**
- **Microsoft's loader unloads the DLL** right after
  `CreateWebViewEnvironmentWithOptionsInternal` when `DllCanUnloadNow`
  gives any success code, `S_FALSE` included, which took the environment's
  code away under it (the program then ended without a word). The DLL pins
  itself in memory and answers `E_FAIL`. Found by running the DLL under the
  real loader on Windows (with `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`), which
  also showed the loader calls it on the program's own thread.
- **Proton's Wine has a seccomp filter of its own**: it traps (`SIGSYS`)
  every system call made from below address 0x700000000000, to catch
  Windows programs' direct calls. The engine, started from a Wine process,
  inherits it (filters can't be removed) but not Wine's handler, so
  Chromium was killed making its first page. Every engine process started
  under such a filter handles `SIGSYS` itself: the trapped call is made
  again from libc (above the line) and its answer put back. Only calls from
  code loaded low are trapped (the engine's own program; the first seen was
  `socket`), so the cost is small.
- **The bottle's own filter ended a program** for a call in the 32-bit or
  x32 numbering other than Wine's two; such calls now fail instead
  (`docs/bottles.md`), as Chromium tries one.
- **Wine's registry files double every backslash** in key names; the
  runtime's key was first written with single ones and read as a different
  key.
- **Several calls often arrive in one read** of the FIFO; the engine waited
  for more while the rest sat in its buffer.
- **Embedded pages use Alloy style** (as Jalousie's own), a plain page in a
  child of Wine's X11 window.
- **DevTools keeps scripts for new documents only with the Page domain
  on**: `chrome.webview` was missing until the engine sent `Page.enable`
  first; and a page's calls wait until that script is in place, or the
  first document went without it.
- **The WebView2 SDK's .NET wrapper adds a host object helper** to every
  web view (`AddHostObjectToScript` with its own name) and fails without
  it, which stopped both SASFlat Studio and Quill; the DLL takes that one.
- **Chromium's pop-up blocker** stopped a page's `window.open` without a
  click before the program heard of it; the engine runs without it, as a
  page's new windows go to the program (`NewWindowRequested`) either way.
- **DevTools commands sent from inside a DevTools callback** trip
  Chromium's observer re-entrancy check (an error in the log, fatal in
  later versions); calls the program made before the page was ready are
  now run as tasks of their own.
- **Alloy pages have no zoom keys**: Ctrl+wheel and Ctrl+plus, minus and
  0 did nothing, where Edge zooms (unless the program turns
  `IsZoomControlEnabled` off). The bridge script catches them and the
  engine zooms in Edge's steps, telling the program
  (`ZoomFactorChanged`). And **Chromium keeps zoom per site**, so a page
  from another site went back to 100%; the engine puts the web view's own
  zoom back on every page, as Edge keeps it.
- **Each web view's browser starts on `about:blank`**, which Chromium
  keeps in the history, so `CanGoBack` was true on the program's first
  page and `GoBack` went to a blank page. The engine leaves that entry
  out. (Starting with no page at all would hold the bridge script, and so
  everything, until a first page.)
- **That first `about:blank` also finished loading after the program's
  own first navigation had begun**, now and then, and was reported as the
  program's page loaded: Quill's `document` control then filled the blank
  page, which its own page replaced (a white control; seen once in a
  handful of runs in the VM). Loads of the browser's first `about:blank` are no longer
  reported, as Edge reports none before the program's first navigation.

**Its quirks so far** (for the documentation standard; each a difference
from Edge's WebView2):
- **No Chromium sandbox in bottles** (above): the bottle's sandbox is the
  page's only one.
- **Host objects** (`AddHostObjectToScript`, `chrome.webview.hostObjects`)
  aren't there yet; a program adding one gets `E_NOTIMPL`.
- **A page's new window opens only if the program gives it a web view**
  (`NewWindow`); left to the default, none opens (Edge would open one), and
  a given one has no `window.opener`.
- **Edge's own context menu, status bar and DevTools window** aren't
  there; Chromium's plain context menu shows instead.
- **Printing is Chromium's print preview** (as in Jalousie), inside the
  web view, not Edge's print dialog; printers come from CUPS under "See
  more", and Save as PDF works.
- **Downloads go straight into the person's Downloads folder**, as Edge's
  do by default, but without Edge's downloads flyout, and the program
  isn't asked first (`DownloadStarting` isn't raised).
- **Links a program sends to the web browser open in Jalousie** (step J8),
  web addresses only (see J8's quirks).
- **Accelerator keys** (`AcceleratorKeyPressed`) are keys pressed with
  Ctrl or Alt, and the function keys; the program can take them (its
  menus' and form's shortcuts work from the page). Keys that make no
  character on their own (the arrows, Escape, Tab) stay with the page,
  where Edge puts them to the program too: each key put to the program is
  held a moment for its answer, too long for moving about a page. A key
  the program doesn't answer within 0.4 s goes on to the page.
- **Only 64-bit programs**; a 32-bit WebView2 program doesn't find the
  runtime.
- **Only bottles made after the runtime was installed** have it (it is set
  up when a bottle is made).
- **Each program's engine runs alone**: two programs with the same web data
  folder can't both use it at once (the second gets no web view).
- **There is no D-Bus in a bottle**: Chromium writes errors about it to the
  program's standard error, harmless (nothing in a web view needs it).
- **The page can go blank for a moment** when the program's window is
  clicked back, shown again or resized (white, the colour of the program's
  window behind the page), until the engine has Chromium draw it again, a
  fraction of a second later (below, R12). In Edge the page is a window or
  visual of its own and nothing else draws over it.
- **Chromium switches** come from `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`
  or the program's `AdditionalBrowserArguments`, as in Edge (the variable
  wins); Edge's own switches that aren't Chromium's mean nothing here.

**R12: the page white after clicking back (2026-12-04).** On the
maintainer's M4700 (AMD FirePro, R11), StepBench (a .NET 10 WinForms
program with Microsoft's WinForms WebView2 control filling its window)
went completely white when its window was clicked back after another
window had the keyboard; a second click in the page brought it back.
What was found:
- **The page's Chromium window is a child of the program's X11 window**,
  and other programs draw there. Wine draws the program's window from its
  own copy of it (its window surface) with `IncludeInferiors`
  (`dlls/winex11.drv/bitblt.c`), over the windows inside it, the page's
  included; where the page is, its copy holds only what the program
  painted there. WinForms' control paints nothing (its `WM_PAINT` only
  validates) and has `WS_EX_TRANSPARENT`, so Wine's server doesn't clip it
  out of the form's own painting: Wine's copy there is the form's white
  background. Wine draws its copy again for each Expose on its window. The
  X server tells nobody that a window was drawn over by another client's
  `IncludeInferiors` drawing, so Chromium never knows its page has gone.
- **With a graphics card, Xwayland flips**: when one window covers its
  whole top-level window (Chromium's GPU process's window, inside the
  page's, in StepBench), Xwayland shows that window's own buffer instead
  of the top-level's and makes it the window's pixmap, and stops again
  when the window changes (`hw/xwayland/xwayland-present.c`; a flip needs
  a buffer the compositor can take straight from the GPU, so only with a
  graphics card). Between them, what the program's window shows can stop
  being Chromium's last frame without Chromium hearing of it.
- **The VM doesn't show it**: StepBench itself, `wv2test winforms` (hosted
  the same way) drawn in software and with OpenGL (Mesa's software
  OpenGL, a GPU process and its child window, `chrome://gpu` "Hardware
  accelerated"), at 100% and 125%, clicked back, by Alt+Tab, minimised and
  shown again, maximised: the page stayed. With a window manager that
  supports `_NET_ACTIVE_WINDOW`, Wine doesn't take the foreground from a
  window that loses the keyboard to another program's (`focus_out` in
  `dlls/winex11.drv/event.c`), so the program gets no `WM_ACTIVATE` on the
  way back (none in the VM's runs) and has no reason to paint; that points
  at the flips, which the VM can't make (QEMU in the build container has
  no OpenGL display, so no virtio-gpu with virgl either).
- **What brings the page back is a new frame from Chromium** (the second
  click). So the engine now watches the program's window too (any number
  of X clients can ask for its events) and, when it is exposed, activated
  or deactivated (the window manager's `_NET_WM_STATE`), resized or shown,
  sends the page's windows an Expose of their own 60 ms, 250 ms, 700 ms and
  1.5 s later (once Wine has drawn its copy): Chromium takes an Expose as
  damage and draws the whole page again, with or without a GPU process
  (Jalousie's `overdraw.rs`). `JALOUSIE_WEBVIEW_DEBUG` logs both through
  the program's output (Wine gives the engine no output of its own); with
  `no-redraw` in its value the page isn't drawn again (for finding out).
- **Test**: `webview-focus` (the click back, Alt+Tab, minimised and shown,
  in software and with OpenGL: the page's colour and the engine's redraw
  after each), and `manual/webview-stepbench` with StepBench itself.
  Whether the M4700 is fixed is for the next real-hardware test (StepBench
  clicked back after another window, several times; with
  `JALOUSIE_WEBVIEW_DEBUG=1` the redraws are in its output).
- **Also new**: `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` and the program's
  `AdditionalBrowserArguments` (Edge's, appended to the engine's command
  line), which is how the VM tests have the engine draw with OpenGL.

### J5, done 2026-11-14

The shield. Ads and trackers are blocked inside the browser by Brave's
open-source blocking engine (adblock-rust, in Jalousie) with uBlock
Origin's default lists: EasyList, EasyPrivacy, and uBlock Origin's own filters, privacy,
badware, quick-fixes and unbreak lists. The lists are taken from uBlock
Origin's `uAssets` repository at one commit (with its copies of EasyList
and EasyPrivacy) and turned into the engine's file when Jalousie is built
(`jalousie-shield`, run by the recipe), with uBlock Origin's scriptlets and
stand-in files as Brave packs them (`adblock-resources`). Reading the file
takes Jalousie a moment as it starts, on a thread of its own.

- **Requests** a page makes for ads and trackers are cancelled on
  Chromium's network thread, or answered with uBlock Origin's harmless
  stand-in where its lists say so (scripts a page breaks without).
- **Elements** the lists hide are hidden: the site's own rules and the
  general ones as a style sheet as the page starts, and the rules for
  class names and ids as the page reports them (a watcher in the page).
  uBlock Origin's scriptlets for the site run as it starts.
- **The shield button** in the toolbar shows how many requests it blocked
  on the page; its panel turns the shield off (or on again) for the site,
  kept in `jalousie.ini` as `shield_off = site, site ...` (a site is its
  host without `www.`), and loads the page again.
- **Tracking parameters** (`utm_` ones, `fbclid`, `gclid`, `msclkid` and
  others) are taken off the address of every page and frame a page goes
  to, before the request leaves.
- **Global Privacy Control**: every request carries `Sec-GPC: 1`, and
  `navigator.globalPrivacyControl` is true.
- **WebRTC** tells sites only the address the computer reaches the
  internet by, not its local addresses (Chromium's
  `default_public_interface_only`).

Test: `jalousie-shield` (a news site on the test host with real ad and
tracker addresses, every host name mapped to it).

A page's first requests come on the network thread before CEF's frame has
the page's address (it has the one before's, or none), so whether the
shield is on is judged by the site the request says it is from
(`asking_page`, 2026-12-19). Before, a site the shield was turned off for
could still have its first scripts blocked, and a page after one with the
shield off could have them let through. In the VM, with its processors
busy, 32 requests in 24 page loads came that early. `jalousie-shield`
failed now and then for it.

Found by its test: **Chromium asked Google's servers for the time**
(`clients2.google.com/time`) soon after starting, against "no Google
services"; Jalousie now switches that off (`NetworkTimeServiceQuerying`),
and the test checks that nothing goes to `google.com`.

Quirks and limits:

- **The lists are as new as Jalousie**: they come with each browser update
  (every week or two), not daily as in uBlock Origin.
- **uBlock Origin's procedural rules** (`:has-text()` and the like) and
  HTML filtering aren't done (the engine doesn't do them), and its
  "trusted" scriptlets aren't used.
- **Scriptlets run as the page starts**, which can be just after a page's
  first script: a few sites' ad-blocker detectors may still notice.
- **Pages aren't blocked by the shield itself**: going to a site on
  uBlock Origin's badware list isn't stopped by the shield, though what it
  loads from listed hosts is; from R12, sites on Transom's dangerous-site
  lists get a warning page first ("Dangerous sites" below).
- **Turning the shield off for a site** also leaves its tracking
  parameters; Global Privacy Control is sent either way.
- **The count is of addresses blocked** (each once, stand-ins included)
  for the page shown; it starts again with each page. (Until J6 it counted
  requests, so a page's preload scanner made scripts count twice.)

### J6, done 2026-11-14

Cookies and consent boxes, as agreed in "Decided" above.

- **Every site is forgotten by default**: its cookies, and the storage of
  the addresses it was seen at, are deleted when the last tab that showed
  it closes. A site is a registrable domain (`google.com` for
  `mail.google.com` and `accounts.google.com`), as cookies are shared that
  way. Each tab keeps the sites it has shown until it closes, so a sign-in
  that goes through another site and back in the same tab works.
- **Closing the last window keeps the session's sites** (their tabs come
  back next time); when Jalousie starts, the cookies of sites that are
  neither kept nor in the session go.
- **Keeping a site**: the site panel (the icon left of the address) keeps
  it, stops keeping it, or forgets it at once; after a sign-in form is sent
  (a filled-in password box) the address bar offers "Keep signed in". Kept
  sites are in `jalousie.ini` as `keep_sites = site, site ...`.
- **Third-party cookies are refused** (Chromium's own setting).
- **Consent boxes** are answered "reject all" by DuckDuckGo's autoconsent
  (MPL-2.0, its standalone script with its rules for the common consent
  managers and its detection of others), which hides a box it knows before
  it shows. It runs as each page starts, and in frames whose host looks
  like a consent manager's.

Test: `jalousie-cookies` (small sites on the test host, every host name
mapped to it).

Quirks and limits:

- **Storage left by a crash stays** until the site is visited and closed
  again (cookies are cleared at start; Chromium can't list storage by
  site).
- **A site's storage goes for the addresses it was seen at in a tab**; a
  site only ever seen in a frame keeps its (partitioned) frame storage
  until Jalousie clears it.
- **Consent boxes that only offer "accept"**, or that the rules don't know
  and the detection misses, stay for the person to answer: accepting is
  left to them, as agreed ("accept only when the site doesn't work
  otherwise").
- **The "Keep signed in" offer** comes from forms with a password box;
  sign-ins without one (a code by email, a passkey) don't bring it: keep
  such sites from the site panel.
- **Forgetting when the browser closes** instead (agreed as a setting;
  since 2026-11-14): `forget_sites = when-browser-closes` in
  `jalousie.ini` (the default is `when-tab-closes`). Closing a tab then
  forgets nothing; when the last browser window closes, every site that
  isn't kept is forgotten, the session's too, so its tabs come back next
  time signed out. There is no switch for it in the browser yet, only the
  file.

### J7, the password vault (2026-11-18)

Details decided by the maintainer on 2026-11-18 (the decisions table above).

- **The vault key** is 32 random bytes per person, kept by Transom's authd
  in `passwords.ini` beside the password's hash, wrapped with a key derived
  from the Transom password (yescrypt with a setting of its own, the
  scheme sign-in uses; `accounts.md`, "The sign-in keyring"). Signing in
  opens it; authd holds it while the person's desktop runs and forgets it
  when the desktop ends. Changing your own password wraps it again in the
  same write.
- **Only Jalousie gets the key**: the browser process of
  `/usr/lib/jalousie/jalousie`, started with Jalousie's own arguments
  (pages, `--jalousie-app=`) and none of Chromium's switches, without
  preloaded libraries (`LD_PRELOAD`, `LD_AUDIT`, `LD_LIBRARY_PATH`), inside
  its owner's desktop. Bottled programs can't reach authd at all.
  From the seventh update it must also have been started by the desktop
  itself (the start menu, the taskbar: its parent is the desktop's shell,
  a child of the compositor the sign-in program started); a Jalousie
  started another way (a link opened from another program) asks for the
  Transom password once on the secure prompt before the vault opens.
  Otherwise a program of the same account could start the browser under
  its own control and take the key (the maintainer's decision, 2026-11-24;
  `security-review.md`).
- **Saved logins** live in `vault.bin` in Jalousie's data folder
  (`~/.local/share/jalousie`), encrypted with the key (ChaCha20-Poly1305)
  and readable by the person only. Each belongs to one site exactly: its
  scheme, host and port.
- **Saving**: after a sign-in form is sent (a filled password box, by its
  button, Enter or the form's own sending), the address bar shows "Save
  password"; its panel offers Save (or Update, for a saved name with a new
  password), Never for this site, and Not now. On a sign-in in two steps
  (the name on one page, the password on the next), the name typed on the
  first page in the last 10 minutes, in the same tab and site, is used.
- **Filling**: a click in a name or password box of a site with saved
  logins lists them under the box; the one picked is filled into the name
  and password boxes. Never on load.
- **A strong password**: a click in a new-password box (a sign-up or
  change-password form, as its page marks it) offers "Use a strong
  password": 20 characters of letters, digits and `- _ . ! ?`, with at
  least one of each, put in that box and the boxes after it (its repeat).
  Sending the form then offers to save it. A new password's box doesn't
  list the saved logins.
- **Chromium's own form filling is off** (its suggestions from what was
  typed before, addresses, cards, and its password manager): it kept what
  people type into forms, and its suggestions covered the vault's list.
- **The passwords page** (the menu's Passwords, `jalousie://passwords/`)
  lists each site and name, with search, Import, Export, Show, Copy and
  Remove (all reachable with Tab), and the
  sites never saved for. Showing or copying asks for the Transom password
  on the secure prompt (the live account confirms); one answer covers five
  minutes. Import reads a CSV export from Chrome, Edge, Firefox or
  Bitwarden (columns found by their names; a saved site and name takes the
  imported password). Export always asks, then writes `Jalousie
  passwords.csv` to Downloads in Chrome's layout, readable by the person
  only.
- **A forgotten password**: an administrator setting a new one drops the
  vault key (it can't be opened any more), so the saved passwords are
  lost. Jalousie sets the old file aside as `vault-unreadable-<time>.bin`,
  never deleting it, starts an empty vault, and the passwords page says
  why.
- **authd started again** (its key memory gone) leaves the vault locked:
  the passwords page and the list under a login box offer to unlock it,
  which asks for the Transom password on the secure prompt.

Test: `jalousie-vault`.

Quirks and limits:

- **The saved passwords are lost when an administrator resets your
  Transom password** (owner's choice: nobody, administrator included, can
  read them). Export them first if you can, and keep the CSV safe.
- **The live account's passwords last until shutdown**: it has no
  password to protect a stored key, so a new one is made each time its
  desktop starts.
- **Only the page's own sign-in form is saved and filled**: a sign-in
  inside a frame from another site (some banks embed their login) isn't.
- **A login is filled only on its exact site**: one saved on
  `accounts.example.com` isn't offered on `www.example.com`, nor an
  `http://` login on `https://`.
- **The list under a login box is chosen with the mouse**: the page keeps
  the keyboard, so arrow keys don't reach it. Clicks in it count only after
  it has been up for 0.4 seconds, so a page can't slip it under a click
  meant for something else.
- **A saved login can't be edited**: remove it and save it again, or
  import it.
- **The offer takes the name and password as sent**; a sign-in sent by
  script without a form or button (rare) brings no offer.
- **Private windows fill saved logins but never offer to save** one.
- **Copying puts the password on the clipboard**, where it stays until
  something else is copied.
- **The exported CSV isn't encrypted**: delete it once used.
- **Jalousie started outside the desktop** (a text console, SSH) has no
  vault: authd gives the key only inside the person's desktop.
- **What the vault guards against**: someone with the disk, other
  accounts, and bottled Windows programs. A Linux program running as you
  while you are signed in is trusted as Chrome on Linux trusts it: it
  can't get the key or read the file, but it could drive Jalousie's
  windows (the list under a login box fills a page with no prompt).
  Showing, copying and exporting need the secure prompt, which no program
  can answer.
- **A generated password may not suit every site**: one that refuses
  symbols, or wants something longer, needs a password typed by hand.
- **Forms no longer suggest what was typed in them before** (Chromium's
  form history, off with its form filling): only logins come back, from
  the vault.
- **Under tests that remap host names** (`JALOUSIE_TEST_HOSTS`), the vault
  serves only `.test` sites, so a remapped real site is never given a
  password.

### J8, done 2026-11-14 (but the update pack)

Jalousie as part of Transom. The signed update pack moves to roadmap step
14 (signed updates): it needs the signing key and update server that step
brings, and the release key will be the maintainer's.

- **Links from Windows programs open in Jalousie.** Wine sends a program's
  web link (ShellExecute, .NET's `Process.Start`) to winebrowser, which
  runs `xdg-open`. In a bottle that is Transom's own (`transom-bottle`
  under that name, first in the bottle's PATH), which writes the address
  to the desktop shell's links socket (`$XDG_RUNTIME_DIR/transom-links/`,
  a folder bottles see read-only, so a shell started again is still
  reached). The shell opens it with the app for its scheme: Jalousie,
  outside the bottle.
- **Only web addresses leave a bottle this way** (http and https, up to
  8 KB, no spaces or control characters), and at most five in ten seconds,
  so a program can't open files or programs outside its bottle, or bury
  the desktop in tabs.
- **Jalousie is the default browser for Linux programs too**: `xdg-open`
  is `transom-open`, which now takes addresses (the app whose desktop file
  takes `x-scheme-handler/<scheme>`) as well as files; `.html` and `.pdf`
  files already opened in Jalousie.
- **Sites as apps.** "Install as an app" in the menu asks the page for its
  web app manifest (the name and icon a site gives its app), then asks for
  the name in the toolbar (the manifest's short name, else the last part of
  the page's title). The app gets a desktop file in
  `~/.local/share/applications` (`jalousie-app-NAME.desktop`, started with
  `jalousie --jalousie-app=NAME`) and its icon in Jalousie's data folder;
  it shows in the start menu and taskbar under its own name and icon. Its
  site is kept (an app is something one stays signed in to). With no
  manifest icon, the icon is the page's largest PNG `link rel=icon` of 48
  pixels or more (Word's and Excel's pages give theirs so), else its touch
  icon, else its tab icon, else Jalousie's.
- **An app's icon can be changed** in its window's menu (Icon, the
  maintainer's request after installing Word and Excel): the site's
  own; Jalousie's in the colour scheme's colour (`Icon=jalousie`, which
  Transom's shell colours as it does Jalousie's own); Jalousie's on a tile
  of one of seven colours (`apps/ID.colour-RRGGBB.svg`); or a picture
  chosen in Transom's Open dialog (PNG, JPEG or SVG up to 4 MB, copied to
  `apps/ID.picture-N.EXT`). Each choice is a new file name and replaces
  the desktop file, whose folder's time the shell checks as it updates
  the taskbar, so the new icon shows at once (the shell keeps icons by app
  and icon file). Test: `jalousie-app-icons`.
- **An app's window** has one row: back, forward, reload, the page's title,
  downloads, the menu and the window buttons; no tabs or address bar. When
  its page leaves the app's site (a redirect), the other site's host shows
  beside the title. A link to another site, or to a new tab, opens in the
  browser window. Its menu opens the page in Jalousie, and uninstalls the
  app.
- **Gmail per account**: installed from each account's page
  (`mail.google.com/mail/u/0/`, `/u/1/` ...). Both are offered the name
  "Gmail": give the second its own (say "Gmail, work") in the toolbar as it
  is installed, or the start menu shows two of the same name.
- **Started from its start-menu entry, an app opens alone**: the browser's
  last session comes back when a browser window is first asked for.
- **A downloaded Windows program** (`.exe`, `.msi`) offers "Install in a
  bottle" in the downloads list: Transom's usual install into a new bottle,
  which asks first.
- **Transom's start menu and taskbar read the installed apps again** when
  the start menu opens and when a window of an app not known yet appears
  (before, an app installed after sign-in showed only after the next one).

Tests: `bottle-links` (a bottled program's link opens Jalousie; the
bottle's `xdg-open` refuses a file address; Transom's `xdg-open` opens a
second page in the same Jalousie), `jalousie-apps` and `jalousie-app-icons`.

Quirks and limits:

- **File addresses from Windows programs don't open** (`file:///C:/...`,
  as some programs open a saved report): only web addresses leave a
  bottle.
- **Mail links** (`mailto:`) from Windows programs don't open: Wine sends
  them elsewhere, and Transom has no mail app.
- **An app is one address**: what its manifest calls its scope, start
  address and display mode isn't used (it starts where it was installed,
  and its site is its scope).
- **Uninstalling takes the app out of the start menu at once**, with no
  question; its site stays kept (the site panel stops keeping it).
- **Installing leaves the page's tab in the browser**, where Chrome moves
  it into the app's window.
- **App windows aren't in the session**: they don't come back when
  Jalousie starts again.
- **A page Jalousie is asked for while another program has the keyboard**
  (`jalousie URL` from Terminal, a Windows program's link) opens in a
  browser window that stays behind that program's: a program may only
  bring its windows forward while one of them has the keyboard
  (docs/desktop.md). The browser window's taskbar button shows it. A link
  from an app's window does bring the browser window forward.

### Reader mode, done 2026-11-26

The page's article as clean, readable text: **F9** (Edge's key for its
Immersive Reader; Chrome has none), the book at the right of the address
bar, or the menu's Reader mode. The same key, the book again, Esc or the
view's own "Leave reader mode" button go back to the page. It is there for
web pages and files, not for Jalousie's own pages.

- **What it shows**: the title, the byline and date when the page has
  them, then the article's paragraphs, headings, lists, quotes, tables,
  images (with their captions) and links, in one column of about 650
  pixels in Transom's font at 19 px, with a bar at the top giving the site
  and a reading time (230 words a minute). Light or dark as Jalousie's
  theme (Transom's own setting by default), with the accent for links and
  quotes; changing the theme changes a reader view already open. Ctrl+plus
  and minus make its text larger or smaller, as they zoom the page.
- **What it leaves out**: menus, the site's header and footer, sidebars,
  ads, sharing buttons, related stories, newsletter boxes, comments, forms,
  video and sound, frames, and all of the page's scripts and styles.
- **How the article is found**: a script of Jalousie's own, put into the
  page only when asked for (nothing runs on pages that don't use it),
  scores the page's blocks in the way of Mozilla's Readability: text in
  paragraphs (length and commas), few links, class and id names that hint
  at an article (`article`, `content`, `post` ...) or at clutter (`nav`,
  `sidebar`, `comment`, `ad` ...), and hidden boxes left out. Jalousie's
  own code, not Readability itself, so no licence is added.
- **No article**: a page with less than about 500 characters of article
  text (a search page, a web app, a sign-in form) gets a short note at its
  top instead, "Reader mode: this page doesn't seem to have an article to
  show", which goes after a few seconds.
- **Private and offline**: nothing is sent anywhere and no outside service
  is used; the only things loaded are the page's own images, which the
  page itself had asked for (and which the shield still checks).

Test: `jalousie-reader` (a news page with a navigation menu, a sidebar,
an ad, sharing links, related stories, comments and a footer, and a page
with no article).

Quirks and limits:

- **It shows the page as it is when asked**: a page that builds its text
  with scripts after it has loaded, or loads more as you scroll, shows only
  what was there; ask again (F9 twice) once the page has more. Reader mode
  doesn't follow the page afterwards.
- **Paywalls**: only what the page itself shows is used. Text a site hides
  behind a paywall or a "read more" button isn't there to show, and text it
  only covers over may or may not be (a box that is hidden counts as
  clutter).
- **Articles over several pages** show the page open now; the links to the
  others are left out with the rest of the page's navigation.
- **The guess can be wrong**: a page whose main text isn't in paragraphs
  (a list of short items, a forum thread, a table) may get the note, or
  only part of it may show; a page of short pieces (a home page of
  stories) may show one of them. A byline is found from the page's marks
  for it (`author`, `byline`), so some pages show none.
- **Links within the page** (footnotes, a table of contents) show as plain
  text: the places they lead to aren't kept. Other links work as on the
  page (a click goes there and leaves reader mode; middle-click opens a
  tab).
- **Text inside frames and in web components' own shadow trees** isn't
  read, and video, sound and embedded posts are left out.
- **Leaving it, or going back to the page, is instant**: the page stays as
  it was underneath, still running. Going to another page (a link, Back)
  ends reader mode; coming back with Back shows the page, not the reader
  view.
- **The book and the menu entry show on every web page**, article or
  not: telling ahead would mean running the search on every page that
  loads, which costs time and memory for nothing on most pages. A page
  without one gets the note.
- **Esc leaves it when the page has the keyboard** (as after F9 or a click
  in it); with the keyboard in the address bar, Esc is the address bar's,
  and F9 or the book still work.
- **No settings yet**: the font, its size and the column's width are
  fixed (zoom changes the size), and there is no reading aloud.
- **Printing while it is shown** (Ctrl+P) prints the article as the
  reader view shows it, in black on white, without its bar; printing the
  page as the site laid it out means leaving reader mode first.

### J9, the camera and microphone, done 2026-12-01

Before this, Jalousie had no answer for a page asking for the camera or
microphone, and Chromium (Alloy style, through CEF) refused it: video
calls (Teams, Meet) ran without either. Now a page's getUserMedia brings
Jalousie's own question (the maintainer's go-ahead, 2026-12-01).

- **The question** hangs under the left end of the address bar (in an
  app's window, under its title), in the theme's colours: the site (its
  host and port), what it wants ("wants to use your camera and
  microphone", or one of them), a **Remember for this site** box, and
  **Allow** and **Block**. A frame from another site is named with its top
  page: "cam.example, in a frame of page.example, wants to use your camera".
- **It takes the keyboard**, as the menu does when opened from the
  keyboard: Tab or the arrow keys move between Remember, Allow and Block
  (in that order), Enter chooses (on Remember it ticks the box), Esc puts
  the question aside. Nothing is chosen until Tab or an arrow is pressed,
  and a click or Enter in its first half second doesn't count, so a page
  can't time its question under a click or key meant for something else.
- **Put aside** (Esc, or a click on the page or elsewhere), the question
  waits behind an orange sign in the address bar ("Camera and
  microphone?", "Camera?" or "Microphone?"), which brings it back; the
  page waits for its answer meanwhile. A question not put aside comes back
  by itself when its tab is chosen again or the window gets the keyboard
  back.
- **One question per tab at a time.** Chromium itself passes a tab's
  requests on one at a time: a page asking for the camera and the
  microphone in two calls at once gets one question, then (once answered)
  the next. Jalousie keeps to one question per tab whatever comes: a
  request from the same tab and site while it is asked joins it (it then
  names everything wanted, and the answer goes to all of them), another
  site's (a frame's) waits its turn ("Then 1 more question from this
  tab").
- **Only secure pages are asked**: https, and the addresses Chromium
  counts as secure (`localhost` and its names, the loopback addresses,
  files). Chromium gives an http page no `navigator.mediaDevices` at all,
  so it can't even ask; anything that still came from a page that isn't
  secure (its own or its top page) would be refused unasked.
- **An answer not remembered** holds for that tab's page until it loads
  again (a reload, another address; a page changing its address by script
  keeps it): asked again then. Allowed, the page may ask again without a
  question while it stays (a call that reconnects its microphone).
- **A remembered answer** is per origin (scheme, host and port) and per
  device, in `jalousie.ini`: `camera_allow`, `camera_block`,
  `microphone_allow`, `microphone_block`, each a list (`https://host[:port]`,
  or `https://frame-host in https://top-host` for a frame from another
  site, which is remembered for that top page only). A request is answered
  without a question when every device it wants is allowed; a Block for
  any of them refuses it.
- **Settings**: Jalousie had no settings page; it now has
  `jalousie://settings/` (the menu's Settings), so far with the sites that
  have remembered answers, each with its camera and microphone answer and
  **Remove** (asked again next time). While a page uses the camera or
  microphone, the address bar shows a camera (or microphone) sign; its
  panel says what is in use, forgets the site's remembered answers, and
  opens Settings.
- **Private windows** always ask, show no Remember box ("this answer isn't
  remembered"), save nothing, and use no remembered Allow. A remembered
  Block still refuses there (as in Chrome's incognito windows).
- **A page's own pop-up window** (window.open, which has no address bar
  to ask under) gets a remembered Allow, and is refused otherwise.
- **Screen capture** (until R12 refused unasked; R12: `screen-sharing.md`,
  "Jalousie", and "Screen sharing (R12)" below) goes to Transom's own
  picker through the ScreenCast portal, for a secure tab's own page.
  Before R12, CEF's Alloy style allowed would have handed the page a live
  screen track at once (tried with Chromium's own
  `--enable-media-stream`), with no choice and no sign, which is why it
  stayed off until screen sharing was designed.
- **Other permissions stay refused**, as before: notifications, location,
  MIDI, clipboard and the rest go to CEF's permission prompt callback,
  which Jalousie leaves to CEF's Alloy default (no prompt: refused; not
  exercised by the test). In
  CEF 156 the camera and microphone don't come through that callback (no
  call was seen in the tests); Jalousie would put camera-or-microphone-only
  prompts to the same question if a later CEF sent them there.
- **Device names**: after Allow, the page's device list
  (enumerateDevices) has names: "vivid" for the test camera; for
  microphones "Default" (the one PipeWire chooses) and each source's name
  ("Built-in Audio Analog Stereo"). A track asked for without naming a
  device is "Default". Which device a call uses is chosen in the site's
  own settings; Jalousie's question has no device list.

**Reaching the devices** (checked 2026-12-01 in the VM):

- **The sandbox isn't in the way.** Jalousie keeps Chromium's sandbox for
  its page and GPU processes (seccomp, namespaces) and adds none of its own
  (no Landlock, no seccomp of Jalousie's). Chromium on Linux runs its video
  capture and audio services as utility processes *without* a sandbox
  (`--service-sandbox-type=none`: Chromium's own choice on Linux); the
  video capture service opens `/dev/video0` itself, the audio service
  talks to the sound server. Transom gives the person at the computer
  both devices (an ACL, `hardware.md`), so they open as that person.
- **libpulse was missing.** Chromium records through the PulseAudio API
  when it can load `libpulse.so.0`; Transom had PipeWire's pulse server
  but not the client library, so Chromium fell back to ALSA (through
  PipeWire's ALSA plugin, "PipeWire ALSA [jalousie]"), where it offered
  "Default" and the raw ALSA devices (which bypass PipeWire and can't be
  shared with other programs). Transom now has a `libpulse` recipe (the
  PulseAudio 17.0 client library and `pactl`, no daemon, autospawn off),
  which the `jalousie` recipe depends on: Chromium now reaches the
  microphones through PipeWire's pulse socket, by name, and follows
  PipeWire's default microphone.
- **The camera needed nothing**: V4L2 (`/dev/video*`) is what Chromium
  uses, and UVC webcams appear there; PipeWire's camera portal (which
  Chromium can use instead, off by default) isn't used.

Test: `jalousie-media`. Its devices are as real as QEMU allows, and what
isn't real is said plainly in the test:

- **Microphone**: QEMU's Intel HD Audio codec with a microphone input
  (`hda-micro`), found by PipeWire as "Built-in Audio" and reached by
  Chromium through libpulse: the page gets a live track and the source's
  name. QEMU feeds that input silence (the build container's QEMU has only
  the `none` and `wav` sound backends, neither of which records a signal),
  so samples that aren't silent are checked through the same PulseAudio
  path from a PipeWire source playing a 440 Hz tone (pw-loopback fed by
  speaker-test, made the default microphone): the page's WebAudio
  analyser sees the tone. A real microphone's signal reaching the page is
  for the real-hardware test.
- **Camera**: QEMU has no webcam. The kernel's `vivid` test driver gives a
  real V4L2 device drawing test patterns, which Chromium opens as it opens
  a USB webcam (only the UVC driver itself differs); the page checks its
  picture isn't black. Chromium's fake capture device was not used: it
  would skip V4L2 and the device's permissions altogether.
- **https**: the test site has a certificate of its own; under
  `JALOUSIE_TEST_HOSTS` (tests only) Jalousie accepts a bad certificate for
  a page of the reserved `.test` names, and nothing else. Chromium refuses
  a frame with a bad certificate without asking, but remembers one
  accepted for a page of the same host, so the test opens the frame's
  site as a page first.

Quirks and limits:

- **The question takes the keyboard from the page** until it is answered
  or put aside (Esc); what is typed meanwhile goes nowhere.
- **A question put aside doesn't come back by itself**: the page waits
  (its call screen may say it is waiting for the camera) until the
  address bar's sign is clicked, or the page loads again.
- **A remembered answer is for the exact origin**: `https://meet.example`
  and `https://www.meet.example` are two sites, as are two ports of
  `localhost`. Answers for files are for every file (`file://`).
- **A frame is remembered per top page**: the same video-call frame in
  another site's page is asked again. The top page must let the frame use
  the camera and microphone (`allow="camera; microphone"`), or Chromium
  refuses before Jalousie is asked.
- **A site asking for the camera and the microphone separately gets two
  questions in a row** (Chromium sends its requests one at a time); most
  call sites ask for both at once.
- **Remember saves the answer for each device asked for**: a site allowed
  the microphone alone and later asking for the camera too is asked again
  (naming both); a remembered Block of either device refuses a request
  for both.
- **Blocked sites are told only "not allowed"** (NotAllowedError, as in
  Chrome); there is no way for them to ask again until the answer is
  removed in Settings (remembered) or the page loads again (not
  remembered).
- **Private windows** don't offer Remember, and ask even sites allowed in
  normal windows; a site remembered as blocked is refused there as well.
- **Pop-up windows from pages can't ask**: a call opened in a page's own
  pop-up (window.open) works only for a site already allowed with
  Remember; otherwise open it in a tab.
- **Screen sharing** works from R12 (below), whole screens only.
- **No device choice in the question**; the site's own settings choose
  the camera and microphone. "Default" follows PipeWire's default
  microphone (the last one plugged in, or as set with `wpctl`).
- **A camera another program is using** may give the page an error
  (NotReadableError: many webcams send pictures to one program at a time);
  not tested.
- **The settings page follows the Websites setting** like Jalousie's other
  pages (light unless Websites is Dark mode), not the theme.
- **Chromium's audio and video capture processes aren't sandboxed** on
  Linux (Chromium's choice, above); a fault in a camera or sound library
  runs with the person's rights, as in Chrome on Linux.
- **libpulse writes a cookie file** (`~/.config/pulse/cookie`) the first
  time a program uses it (seen in the test), as on other Linux systems;
  PipeWire's pulse server doesn't need it.
- **Not tested on real hardware yet**: a USB webcam, a built-in camera and
  a real microphone's signal (see the roadmap's next update).

### Screen sharing (R12, 2026-12-04)

A secure page's getDisplayMedia (a call's "share screen") goes to
Transom's picker, drawn by the desktop: "An app wants to share your
screen"; Jalousie asks nothing of its own (`screen-sharing.md`, the
design and its tests).

- **How it goes**: Jalousie lets the request through (`src/sharing.rs`)
  when the page is secure, is the tab's own page and Transom's portal path
  is there; Chromium's PipeWire capturer asks the ScreenCast portal (the
  VM test `jalousie-share` showed CEF's Alloy style does this; no CEF
  patch); transom-portal shows the picker; the page's video is a PipeWire
  stream of what was chosen. Otherwise (not secure, a frame from another
  site, a pop-up, or no Wayland session or session bus) it is refused
  unasked with NotAllowedError.
- **The Sharing chip**: while a tab shares, its toolbar shows a yellow
  "Sharing · Stop" chip; Stop ends the page's screen tracks (the page
  hears `ended`) and the share. Stop on Transom's taskbar ends it too, and
  the chip goes with it, however the share ends.
- **No camera sign for a share**: CEF reports a share as video in use;
  the camera sign shows only for a page given the camera.
- A tab that shares is never frozen or unloaded.

Quirks and limits:

- **Whole screens only**: Chromium asks the portal for screens for a
  page's request, so the picker offers no windows to a web page (OBS and
  other apps get both).
- **Cancel on the picker ends the share at once** rather than refusing
  it: CEF hands the page a track before the portal asks, so the page sees
  a share start and end (its `ended` event), where Chrome would give
  NotAllowedError. Calls show their "you stopped sharing" message.
- **The picker says "An app"**: the portal gives no name for programs
  that aren't Flatpak apps, so neither the picker nor the taskbar's sign
  names Jalousie.
- **The chip can't be hidden by the page while it shares**: the lines
  that keep the page's screen tracks write a message to the page's
  console when the last one ends, and Jalousie then also stops whatever
  screen tracks are left; a page writing that message itself only ends
  its own share (which it can always do).
- **Colours come through Chromium's video conversion**: the test checks
  the frames' colours within 16 a channel.
- **First real calls (R15, the maintainer, 2026-12-15)**: Teams and Meet
  showed no camera, and Meet the microphone as muted, though the WebRTC
  project's camera and microphone pages worked. The cause: Chromium's
  Permissions API (`navigator.permissions.query`) said `prompt` whatever
  the answer, and those sites read it before using the devices. Since
  R16 Jalousie tells Chromium its answers (below).
- **Teams has no video in Jalousie, by decision** (the maintainer,
  2026-12-15): Teams' calls need H.264, which the ready-made CEF builds
  leave out ("no video codecs in common", as in Fedora's own Chromium);
  sound, chat and screen sharing are unaffected. Transom won't compile
  Chromium with H.264 (its patent licence). For Teams video, the unofficial
  Teams for Linux app (a Flatpak in Software, Electron with its own H.264;
  not Microsoft's): R16's video-call test had a full call in it on the
  M4700, video and sound both ways. In Jalousie the same call kept its
  sound, and the camera's preview showed before joining, but both
  pictures went blank once it connected: no codec in common. Meet, Zoom's
  and Webex's web clients are alternatives (compatibility.md, "Video
  calls").
- **Meet sent nothing from Jalousie** (R16, the maintainer, 2026-12-17):
  the preview before joining showed the camera, but in the call the other
  end (Chrome on Windows, and Jalousie on another PC) got neither picture
  nor sound, while Jalousie played theirs. Jalousie's own call video
  works (the WebRTC project's pc1 page on the M4700, and `jalousie-call`
  for VP8, VP9 and AV1). The cause: the screen-sharing lines Jalousie puts
  in every page had locked MediaStreamTrack's `stop` and `clone` and
  getDisplayMedia, and a strict-mode script wrapping them, as call sites
  do, threw "Cannot assign to read only property 'stop'"
  (screen-sharing.md). Fixed in Jalousie a561231: Meet then made and
  received calls with picture and sound both ways (M4700 against Chrome
  on Windows). Teams, tried again, still has no video: H.264 alone.

#### The Permissions API (R16)

A site asking `navigator.permissions.query({name: "camera"})` (or
`"microphone"`) now hears what Jalousie decided: **granted** for a
remembered Allow or one given for the page, **denied** for a Block,
**prompt** before any answer. Jalousie sets them as Chromium's content
settings (`media.rs`), for the asking origin in its top page, while they
hold: a remembered one until forgotten (in Jalousie's settings, the
address bar's panel or `jalousie.ini`), a page's own until the page loads
again or its tab or window closes. What the person's own profile was told
is noted in `media-told` (in Jalousie's data folder), so one left by a
crash is taken back at the next start; a private window's go with it.

- **A page's own answer ends with a reload**, as before, so the reloaded
  page reads `prompt` and asks again; a remembered one reads `granted`.
- Tested in the VM by `jalousie-permissions` (tests/web/perm.html): the
  states before and after Allow, after a reload with the answer
  remembered, and `prompt` again once forgotten.

### No Google services (2026-12-19)

Recording a fresh install's network traffic showed that Jalousie contacted
Google by itself, against *Decided* above. Chromium does, unless each part is
switched off; the tests had a pretend internet, and only one question (the
time) had shown there.

| What | Where | When |
|---|---|---|
| The component updater: 38 MB of Google's extra parts, the Widevine copy protection among them | `update.googleapis.com`, `edgedl.me.gvt1.com` | at the first start, then every few hours |
| A description of each form's fields, for filling in | `content-autofill.googleapis.com` | on every page with a form |
| Whether to offer "AI Mode", and an extension for it | `www.google.com` and the updater | at every start |
| Safe Browsing | `safebrowsing.googleapis.com` | about a minute after starting |
| Reports about a visit, to whoever the site names (Network Error Logging, the Reporting API) | `b.nel.cloudflare.com` for a site behind Cloudflare | at some visits and errors |

Now (`src/quiet.rs`) each is switched off by its own setting, and the seven
addresses that only the browser itself uses don't resolve in Jalousie, which also
stops what the settings miss (the extension came regardless) and what a later
Chromium adds to them. The same goes for programs on the WebView2-compatible
runtime. Test: `jalousie-quiet`, which records the VM's network and fails if
anything but the time servers is contacted; look at it first when CEF is updated.

Quirk: **Chromium's list of certificates withdrawn in an emergency, its
certificate rules and its list of certificate authorities are as new as
Jalousie**: Chrome gets them between versions through the component updater.
An authority distrusted suddenly is still trusted until Jalousie's next update.

### Dangerous sites (R12, 2026-12-05)

Beside the shield: each page a tab goes to (typed, a link, a redirect;
the main frame, not every image and script) is looked up in the lists of
phishing and malware sites Transom keeps on the computer
(`/config/security/lists/dangerous-sites.txt`, written by Transom's list
service: Phishing Army and HaGeZi's Threat Intelligence Feeds, and URLhaus
with an abuse.ch key; `security.md`). The site's name and every name above
it are looked up (`login.phish.example` under `phish.example`), by halving
the sorted file, so the lists take no memory. A listed site gets a
warning page (`jalousie://warning/`) instead, saying which name is listed:
**Go back** (focused; the page before, or a new tab), and a small
*Continue anyway*, which lets that site through until the browser closes
(only the browser's own pages can reach `jalousie://warning/continue`, so
no site can send a person past it). Nothing about browsing leaves the
computer. `[security] browser_lists = no` turns it off. Test:
`jalousie-dangerous`.

Quirks and limits:

- **Only pages are checked**, not what a page loads (frames, scripts,
  downloads from a listed host on an unlisted page); the shield's lists
  handle those that are ads or badware.
- **The lists are as new as the list service's last download** (every 12
  hours by default; none in the first ten minutes after start-up), and on
  the live disc without a data disk they start empty at every start.
- **Continue anyway lasts until Jalousie closes**, for that host name
  only (another name under the same listed site warns again).

## Where it lives

Its own repository and folder, `D:\apps\Jalousie` (started 2026-10-28);
Transom's `jalousie` recipe builds it from a pinned commit, as it does any
other recipe's sources (`tools/tb` mounts it read-only at
`/projects/Jalousie`). The design stays here for now.

## The engine's source (2026-12-15)

The CEF build Jalousie ships is a ready-made one (CEF's Linux minimal
distribution), so Jalousie's own source doesn't hold Chromium's. libcef.so
carries LGPL code: FFmpeg (LGPL-2.1-or-later, Chromium's decoders) and
parts of Blink inherited from WebKit and KHTML (LGPL-2.0-or-later). The
LGPL asks whoever passes the binary on for its source and for a way to
change and swap it: Jalousie loads libcef.so as its own file, so with the
source a person can build their own and put it in its place.

So every release publishes, beside Jalousie's source archive
(`tbuild sources`; [recipes](recipes.md), "Sources of a release"):
- **Chromium's source** at the version CEF names, Google's "lite" release
  tarball (all the source, without test data; 2.0 GB), checked against
  Google's published hash;
- **CEF's source** at the commit it names (3.6 MB): its patches to
  Chromium, its own code, and `tools/automate/automate-git.py`, the script
  its binary builds come from.

Both are pinned in the jalousie recipe (`[published.chromium]`,
`[published.cef]`) and change with `[source.cef]`: a new CEF build means
the matching Chromium version and CEF commit (both in the CEF build's
README.txt) and their hashes. The files are about 2 GB for each CEF
version, kept with each release on GitHub Releases (no charge; each file
under 2 GiB), not in any repository; a Transom release that keeps the same
CEF publishes the same files again. CEF doesn't publish the exact settings
its builder used, beyond its documented automated build. Building CEF
ourselves (exactly matching source, our choice of codecs) stays a later
decision of its own (the Engine row under "Decided").

## Not the browser's job

Sending mail from an address whose mail is forwarded to Gmail is not a
browser matter: Gmail's own "Send mail as" covers it, with the address's
SMTP server or a mail-sending service (owner, 2026-10-27: not a priority).
