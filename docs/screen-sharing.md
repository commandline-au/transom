# Screen sharing and the screenshot tool

R12's main item (the maintainer's go-ahead, 2026-12-01): sharing the screen
or one window with a video call or a recording app, and a screenshot tool
alongside it, the two sharing one capture path. This page records the
design, what the VM tests found and fixed (phase 1, merged into main
2026-12-04; phase 2, the soaks and the rest the VM can do, 2026-12-04),
and what is left (real hardware); the steps and their state are near the
end.

Before R12 nothing could capture Transom's screen: Jalousie refused
getDisplayMedia (`browser.md`, J9: CEF's Alloy style would hand a page a
screen track with no picker and no sign), transom-portal had no ScreenCast
or Screenshot backend (`flatpak.md`), and remote desktop (`remote.md`)
draws a session of its own, so it can't see the live screen.

## Aims

- **Nothing captures without the person choosing it**, on a picker no app
  can draw, cover, read or click, or by pressing a screenshot key. No
  "remember this app" for now: every share asks.
- **Always visible while it lasts**: a sign on the taskbar with Stop, and a
  border round what is shared; Stop works whatever the app does.
- **The standard path**, so the apps people use work unchanged: a PipeWire
  video stream through xdg-desktop-portal's ScreenCast portal (Chromium and
  so Jalousie, OBS, Firefox, Zoom's and Teams' Linux apps, Flatpak apps),
  and the Screenshot portal.
- **Cheap when idle, bounded when busy**, on the dv6 too: no frames while
  nothing changes, at most 30 a second by default.
- **No new leaks** in the compositor that the tenth update's 3 h desktop
  soak found flat (`roadmap.md`): the heavy, less proven parts (PipeWire)
  stay out of it.
- **A screenshot tool as handy as Windows' Snipping Tool**, for bug
  reports above all: Print Screen, Windows+Shift+S, markup, redaction,
  a delay, the pointer on or off.

## What others did (researched 2026-12-01)

| Project | Capture | PipeWire producer | Picker |
|---|---|---|---|
| **smithay** (the library) | `ext-image-capture-source-v1` and `ext-image-copy-capture-v1` handlers on master (PR #1902, merged 2026-02-03); no wlr-screencopy handler. **Not in any release**: 0.7.0 (2025-06-24) is still the newest, and master has since replaced the `delegate_*!` macros with `Dispatch2` (PR #2008) | none | none |
| **niri** | in the compositor; also wlr-screencopy (`src/protocols/screencopy.rs`) and, since 2026-09, ext-image-copy-capture on smithay's handlers (PR #4554) | **in the compositor** (`src/screencasting/pw_utils.rs`, pipewire-rs 0.10), its loop driven from the compositor's event loop; implements Mutter's D-Bus API (`src/dbus/mutter_screen_cast.rs`) so xdg-desktop-portal-gnome does the portal | GNOME's portal dialog |
| **cosmic-comp + xdg-desktop-portal-cosmic** | cosmic-comp implements ext-image-copy-capture (`src/wayland/handlers/image_copy_capture/`) | **in the portal process**, one thread per stream (`src/screencast_thread.rs`); the portal allocates GBM dmabufs or memfds (`src/buffer.rs`) and the compositor draws into them | the portal's own libcosmic layer-shell dialog with screencopy thumbnails (`src/screencast_dialog.rs`) |
| **xdg-desktop-portal-wlr** | wlr-screencopy; ext-image-copy-capture since v0.8.0 (2025-10-21) | in the portal (`src/screencast/pipewire_screencast.c`): dmabuf with the compositor's modifiers, shm fallback | an external chooser command (slurp, wofi ...) |

What their trackers teach (niri's issues): PipeWire casting on NVIDIA grew
by 100-440 MB an hour from per-texture fences in smithay's GLES renderer
(#4729, open); an app asking for an unlimited frame rate ran shared memory
out (#4655); offering 10-bit formats broke consumers (#3145, #4393); an
invalid modifier gave black frames on Intel (#4123); a still window sent
one frame and Zoom showed blank (#4587); several casts at once (#2302).
pipewire-rs has open soundness issues around listeners and stream
lifetimes (#103, #109, #121, #123: dropping a listener after its stream is
a use-after-free in safe code; #124).

Chromium (and so Jalousie): `content/public/browser/desktop_capture.cc`
allows PipeWire whenever the build has it, and libwebrtc
(`modules/desktop_capture/linux/wayland/`: `screencast_portal.cc`,
`shared_screencast_stream.cc`) uses the ScreenCast portal when
`XDG_SESSION_TYPE` is `wayland`, whatever the toolkit draws through. CEF's
Alloy style (`libcef/browser/media_access_query.cc`) sends getDisplayMedia
to `OnRequestMediaAccessPermission` as `DESKTOP_VIDEO_CAPTURE` and has no
picker of its own; CEF declined to add a Wayland picker (issue #4053:
"should be done upstream"). Checked here: the CEF 156.0.14 build Jalousie
uses contains the ScreenCast portal code and loads `libpipewire-0.3.so.0`
at run time.

The portal: `org.freedesktop.impl.portal.ScreenCast` (CreateSession,
SelectSources with types, multiple, cursor_mode, persist_mode,
restore_data; Start returning streams with PipeWire node ids) and
`org.freedesktop.impl.portal.Screenshot` (Screenshot, PickColor);
xdg-desktop-portal itself opens the app's PipeWire connection
(OpenPipeWireRemote) with permissions on the shared nodes only, so a
sandboxed app sees nothing else. Transom has xdg-desktop-portal 1.22.1,
which has all of this.

## Decided

**The compositor captures; the portal streams** (the cosmic way, not
niri's). The compositor gets one standard protocol,
ext-image-copy-capture-v1, and a small private one for the picker and the
taskbar; PipeWire, its threads and pipewire-rs's sharp edges live in
transom-portal, which can crash or leak without taking the desktop with
it, and is restarted by D-Bus on the next request. The cost is one Wayland
round trip a frame, which is nothing next to the encoding the app does.

**Transom's own ext-image-copy-capture server, not smithay's.** Smithay's
handlers are on master only, behind the Dispatch2 change; moving the
compositor to master, or back-porting them into the vendored 0.7.0 copy,
would put an unreleased, unsoaked chunk of smithay under the soaked
compositor. The protocol is small (sessions, frames, constraints); the
server in `src/transom-compositor/src/capture/mod.rs` is written in the
style of `foreign.rs`, against wayland-protocols 0.32.13's generated code
(already in the lock file). Switch to smithay's handlers when the
compositor moves to a smithay release that has them (`TRANSOM-PATCHES.md`
already tracks that move).

**Sources only from the picker.** The compositor doesn't offer the ext
output or toplevel source managers at all; `transom_capture_v1.pick`
shows the picker, and only the person's choice comes back as a token that
`create_source` turns into an `ext_image_capture_source_v1`. Both globals
are visible only to transom-portal (checked from the socket's peer: the
program `transom-portal`, Transom's desktop binary from the verified
image), as the shell's protocols are only to the shell. Flatpak apps,
which connect through security-context sockets, never see them.

**Every share asks.** persist_mode is always answered 0 and no restore
data is returned. "Remember for this app" may come later for installed
apps only (a Flatpak id or a bottle's app, never an unnamed host program),
stored by authd and listed in Settings; not in R12.

**The picker is the compositor's own view**, drawn like the secure prompt
and the switcher (Slint into a memory buffer, over a dimmed screen, taking
all input), not a window of the shell or of the portal: no client can
cover it or fake it.

**Jalousie asks nothing of its own** for screen sharing: the system picker
is the question, so one share means one question.

**30 frames a second at most by default** (`TRANSOM_SCREENCAST_MAX_FPS`
for trials, up to 60): screen-sharing apps use 5 to 30, and on a weak
computer every frame also costs the app an encode.

## Capture in the compositor

Code: `src/transom-compositor/src/capture/` (`mod.rs` the protocols,
`render.rs` the frames, `picker.rs`, `snip.rs`, `geometry.rs`).

- **Sessions and frames.** A session's constraints are the source's size in
  physical pixels, four shm formats (XRGB8888, ARGB8888, XBGR8888,
  ABGR8888), and, when the GPU can, the render GPU's dev_t and the
  dmabuf formats and modifiers it can draw into (8-bit ones only). A frame
  holds the client's wl_buffer only until it is filled or fails.
- **When frames are drawn.** After a screen is repainted, each session on
  that screen (or on a window mostly on it) with a frame waiting asks its
  damage tracker for damage since its last frame; with some, or for a
  session's first frame, the elements are drawn again into the client's
  buffer. The compositor repaints only when something changed, so an idle
  desktop sends nothing; a session gets at most one frame per repaint.
- **Into what.** A dmabuf is bound and drawn into directly on the primary
  GPU (the GPU that composes; `MultiRenderer` binds on the render GPU), then
  waited for (`SyncPoint::wait`) before `ready`, since the client hands the
  buffer on at once (implicit fences would let the wait go; most Mesa
  drivers attach them, not all). Shm: drawn into an offscreen renderbuffer,
  read back as ABGR8888 (what GLES reads without extensions) and written
  row by row into the client's format and stride.
- **What is drawn.** The screen's windows, and the pointer when the client
  asked for cursors (`paint_cursors`, from the portal's embedded cursor
  mode). Never the compositor's own views: the secure prompt and the lock
  and sign-in screens make the whole picture black while they show; the
  picker, the snip view, the countdown and the sharing border are left
  out (they are drawn after the capture's elements are built). A window
  source is the window alone: its outline (the title bar and all) at 0, 0,
  at the scale of the screen it is on, without the resize band round a
  decorated window or the shadows a program draws round its own (phase 1
  captured the window's bounding box, so a shared Notepad came 12 pixels
  wider and taller than itself, the resize band round it; found by
  `screencast-window`). Menus and other
  pop-ups that reach outside the outline are cut off at it, as Windows'
  window capture leaves them out.
- **Cursor as metadata** (a separate pointer image, as Chromium prefers)
  isn't offered in R12: the portal advertises hidden and embedded, and
  maps a request for metadata to embedded. The ext cursor session exists
  and never enters. Later: SPA cursor metadata from the portal, fed by the
  compositor's cursor session (niri needed PipeWire 1.4.8 for it; Transom
  has 1.6.9).
- **Orientation.** The read-back keeps the rows as smithay's GLES renderer
  leaves them (the top first); turning them by the mapping's `flipped()`
  put every screenshot and shm frame upside down (found in the VM; the
  probe now reads a pixel near the top and the bottom as well). The VM
  has no GPU, so the dmabuf path is still to be seen on real hardware.
- **Fractional scale.** Screens are captured at their mode's size, windows
  at their outline times their screen's scale, rounded up; the picture is
  never resampled.
- **Several screens.** Each screen is its own source; the picker offers
  each, and the portal makes one stream per chosen source (the picker
  chooses one at a time for now; `multiple` is accepted and ignored).
- **Sizes change.** A mode change, a rotation or a window resized: the
  session announces the new size and fails the frame waiting
  (buffer_constraints); the portal renegotiates the stream's size (tested:
  a window maximised and restored, a screen's mode changed, in
  `screencast-window` and `screencast-screens`). In the VM, the second
  screen's first pictures after its mode changed came without the border
  in 2 runs of 4, until something on that screen was drawn again (the
  pointer crossing it); its second screen is a bochs display on a GPU of
  its own, drawn through the multi-GPU path. Not understood yet; to check
  on real hardware (two screens on one GPU), and the taskbar's sign shows
  meanwhile.
- **Ends.** A closed window or an unplugged screen stops its source; the
  session gets `stopped`, the portal ends the stream, the app is told.
- **Hybrid graphics.** Capture draws on the GPU that composes (the
  integrated one: `hardware.md`, Hybrid graphics), where the windows'
  textures already are, and offers dmabufs from that GPU only. A program
  on the discrete GPU is copied to the integrated one anyway to be shown,
  so nothing extra is copied for it.
- **Leaks.** Nothing grows with time: a session keeps one damage tracker
  (element ids and their damage); offscreen buffers and read-backs are
  per frame; frames, sessions and sources go with their objects and their
  client. Grants a client never uses are capped at eight (a screenshot's
  grant holds its picture). The capture soak (Tests) checks this.

**The cost on the dv6** (Radeon HD TeraScale, r600, a 1366x768 screen), to
measure in the test phase: a capture is one more composite of the screen
per frame into a linear buffer, a millisecond or two on that GPU at that
size; the shm path adds a read-back of 4 MB a frame (about 5-15 ms on
r600) and a copy. At the default 30 frames a second while the screen
changes, the compositor's part should stay under a tenth of a core; the
app's encoding (Chromium's VP8 or H.264 in software) is the real cost,
which is why the default stops at 30. Without the firmware pack the dv6
renders in software (llvmpipe), where every frame costs a full software
composite: there, 10-15 frames a second is the realistic ceiling.

## Delivery: the PipeWire stream and the portals

Code: `src/transom-desktop/src/screencast/` (`mod.rs` the D-Bus backends,
`capture.rs` the capture thread, `formats.rs`, `probe.rs`).

- **transom-portal** now also answers `org.freedesktop.impl.portal.ScreenCast`
  (version 5: monitor and window sources; hidden and embedded cursors),
  `org.freedesktop.impl.portal.Screenshot` (version 1: Screenshot and
  PickColor) and `org.freedesktop.impl.portal.Access` (the question
  xdg-desktop-portal asks for a sandboxed app); `transom.portal` lists all
  three. The backends' `version` property is spelt in lower case, as
  xdg-desktop-portal reads it (zbus names it `Version` unless told: the
  portal then took ScreenCast for version 0 and refused every
  `cursor_mode`, found in the VM).
- **Why Access, and why Screenshot version 1** (settled in the VM,
  2026-12-04): xdg-desktop-portal 1.22.1 offers its Screenshot portal (and
  its Camera portal) only when some backend answers Access
  (`init_screenshot` in its `screenshot.c` returns without one), so
  without it no app could ask for a screenshot at all. From a Screenshot
  backend of version 2 on, it first puts every non-interactive request
  to an Access question ("Allow apps to take screenshots?") and keeps the
  answer in its permission store, for the app or for every unsandboxed
  program at once; that would both ask twice (Transom's snip view always
  asks) and remember. With version 1 it passes the request straight on,
  `interactive` or not, and the snip view is the one question. The Access
  backend (`transom-pick ask`, a window with the portal's title, its
  subtitle and body, and its Allow and Deny) is then used by the Camera
  portal alone: a Flatpak app asking for the camera. The portal keeps that
  answer; the window replaces the portal's line about "privacy settings"
  (Transom has none) with how to be asked again (`flatpak
  permission-reset APP`). Test: `screencast` (a non-interactive request
  shows the snip view, no question), `flatpak-share` (the camera's
  question, Deny kept, asked again after the reset, Allow). Start shows the picker (the app
  named from its desktop file when xdg-desktop-portal gives an app id;
  "An app" otherwise) and answers with one stream per choice: node id,
  position, size, source type.
- **One capture thread** holds the portal's Wayland connection and every
  stream, in one poll loop over the Wayland socket, PipeWire's loop and a
  wake-up pipe (D-Bus methods are async and wait on channels, so a picker
  that is open doesn't hold the other portals up).
- **The streams** are PipeWire `Video/Source` nodes that drive
  (`DRIVER | ALLOC_BUFFERS`). Formats offered: the dmabuf formats the
  compositor can draw into with the linear modifier (mandatory), then the
  shm formats; the frame rate variable, the maximum negotiated up to 30.
  Buffers (2 to 8, 4 by default) are allocated in the portal: linear GBM
  dmabufs on the compositor's render node when a modifier was negotiated,
  memfds otherwise; each is handed to the compositor as a wl_buffer
  (`zwp_linux_dmabuf_v1` or `wl_shm`), so frames are drawn straight into the
  buffer the consumer reads. Each buffer carries a header with a
  monotonic time stamp. Tiled modifiers (a little cheaper for the GPU) need
  test allocations to agree on one, as niri and cosmic do: later.
- **Pacing.** A frame is asked for when the last one is out and the frame
  interval has passed; the compositor answers when the screen changes.
  A failed frame goes back to PipeWire marked corrupted.
- **PipeWire safety.** Callbacks only record what happened (and fill in a
  new buffer's memory); the loop acts afterwards, so nothing is borrowed
  twice; listeners are dropped before their streams (pipewire-rs #123).
- **Ending.** The app closing the portal session stops its streams; a
  stream ending by itself (Stop, a closed window) closes the session and
  xdg-desktop-portal tells the app (`Closed`). (The backend's `Closed` has
  no arguments; sent with the app's dictionary, xdg-desktop-portal dropped
  it as the wrong type and the app never heard of a Stop: found in the
  VM.)
- **The Screenshot portal** shows the snip view (below) with the app's name
  on its bar, and takes the chosen picture through a one-shot
  ext-image-copy-capture source in memory; it is saved in
  Pictures\Screenshots and its file URI returned (the document portal
  makes it readable to a sandboxed app). PickColor uses the same view in
  colour mode. The view is shown for every request, `interactive` or not.

**Sandboxes.**

- *The connection the portal hands an app* (OpenPipeWireRemote):
  xdg-desktop-portal makes it, grants the core, the node factory and the
  shared stream's node, and sets the default to none. PipeWire 1.6.9
  marks it `pipewire.access = "portal"`, and WirePlumber 0.5.18's portal
  rule (`find-portal-access.lua`, which only looks after cameras) then set
  the default back to everything (`default: rwxml`, seen in the VM): any
  screen-sharing app, a Flatpak app included, could list and record every
  node, microphones and webcams and other apps' shares. Transom's
  WirePlumber script `transom-portal-share.lua` (loaded by
  `recipes/wireplumber/50-transom-portal.conf`) gives such connections
  (those without the Camera media role) a permission manager that decides
  everything itself: the default none, the core and the node factory, and
  a share's node only when it was made for the same app (transom-portal
  puts `transom.share.app-id` on the stream's node; the connection has
  the portal's `pipewire.access.portal.app_id`). A first try that only set
  the default to none raced with the portal: when WirePlumber came first,
  the portal, which can only lower its own connection's permissions,
  could no longer grant the stream's node, and the app's stream ended at
  once (about one share in two with two shares running, `flatpak-share`).
  Programs that aren't Flatpak apps all have the app id "" and so can see
  each other's shares on these connections; they can open PipeWire's own
  socket anyway. Test: `screencast` (`pw-cli gp` on the app's client: the
  default none, three objects granted, its own node among them),
  `flatpak-share` (the same for a Flatpak app, the host's share not
  granted).
- *The Camera portal's connection* (a Flatpak app allowed the camera,
  then its OpenPipeWireRemote): WirePlumber's rule decides only the
  cameras' nodes on it and gives the app everything else, so an app
  allowed the camera listed 9 nodes, the speakers and another app's
  screen share among them (found in phase 2 by `flatpak-share`, now
  reading frames from the camera after Allow). `transom-portal-share.lua`
  gives these connections (the Camera media role) a second permission
  manager: the default none, the core and the node factory, and the
  cameras (`Video/Source` nodes with the role `Camera`, as WirePlumber's
  V4L2 and libcamera monitors make them) when the permission store says
  the app may use the camera (always for a program that isn't a Flatpak
  app, which xdg-desktop-portal doesn't ask about), as WirePlumber's rule
  decided them. A camera allowed or refused later (`flatpak
  permission-reset`, a new answer) is applied to connections already
  open. Test: `flatpak-share` (the app's camera connection sees one node,
  the webcam, and reads frames from it).
- *Flatpak apps' own PipeWire connection*: Flatpak gives none unless the
  app's manifest asks for PipeWire's socket (OBS's does). Such a
  connection is marked "flatpak", and WirePlumber gives it read and call
  on everything: another app's share and the webcams were listed in the
  VM. `50-transom-flatpak.conf` hides every video object (media class
  `Video/...`) from it, and `transom-refuse-hidden-target.lua` stops
  WirePlumber linking a "flatpak", "bottle" or "restricted" client's
  stream to a video node it names by serial or id (hidden objects are
  otherwise still linked on request). Test: `flatpak-share`.
- *Bottles* get no PipeWire socket since the R12 engine work (bf37e00:
  PipeWire's PulseAudio server's socket for bottles, sound only; S6). A
  share's node is a `Video/Source`, hidden from their connections like a
  webcam; `bottle-audio` now checks it with a share running (not among the
  bottle's sources, no permissions, not linked to the bottle's recordings
  that ask for it by id and by serial).
- *Windows programs in bottles* (Zoom or Teams for Windows) can't share the
  Wayland desktop: Wine has no portal path, and its GDI capture of the
  desktop window sees only XWayland's X11 windows. Their Linux versions,
  and Jalousie for the web versions, are the way. A Wine-side portal
  capture is a possible later item.

## A trusted picker

Code: `capture/picker.rs`, `ui/picker.slint`.

- Drawn by the compositor over a dimmed screen, like the secure prompt;
  it takes the keyboard and the pointer while it shows.
- "*App* wants to share your screen", then the screens (each card shows
  the screen's windows, live, as Alt+Tab draws them) and the windows on
  screen, most recently used first (the 16 most recent; minimised
  windows aren't offered: they aren't drawn, so they would share
  nothing). Share and Cancel; Tab and the arrows choose, Enter shares,
  Esc cancels, a double click shares.
- A screen's card shows its windows, not its wallpaper or taskbar, so a
  screen with no windows on it shows an empty card (the share itself is
  the whole screen). Screens are named by number and model, "Screen 2
  (DELL U2415)", or by connector ("Screen 1 (eDP-1)") when the screen
  doesn't give its model; the taskbar's sign uses the same name.
- Clicks and keys count only half a second after it opens, so an app
  can't time its request under a click or a key meant for something else
  (as Jalousie's camera question does).
- One picker at a time; others wait. The lock screen or the secure prompt
  cancels it (the app is told no), never leaves it under them.

## You are sharing: the sign and Stop

- **The taskbar** (the shell binds `transom_sharing_v1`) shows each share in
  Windows' yellow beside the tray, "Screen 1, with Jalousie", with **Stop**,
  which ends it in the compositor: its sessions stop, its frames fail, its
  source can't be captured again, whatever the app or the portal does. A
  shell restarted mid-share hears of the shares still running.
- **A border** round the shared screen (inside its edge, on that screen
  only) or window (round its outline, kept on the screen the window is
  mostly on, so a maximised window's border is at that screen's edges),
  3 pixels of the same yellow, drawn on screen and never in the pictures (as
  Windows draws one).
- **Jalousie** shows its own sign as well (below).

## Jalousie

Code: Jalousie `src/sharing.rs` (merged into its main 2026-12-04).

- **CEF's Alloy style does use the portal** (the design's main risk,
  settled in the VM with `jalousie-share`): a page's getDisplayMedia,
  let through, goes to Chromium's PipeWire capturer
  (`base_capturer_pipewire.cc`) and its ScreenCast portal client
  (`screen_capture_portal_interface.cc`); the portal asks transom-portal
  and the compositor's picker comes up (Chromium asks for screens only,
  so the picker offers screens), and the page's video shows what was
  chosen (its middle pixel checked in the test, the page's colour, then
  that of a window put over the middle). No CEF patch is needed.
- A page's getDisplayMedia is let through (video only; Chromium on Linux
  has no system sound to share) when the page is secure, is the tab's own
  page (not a frame from another site, not a pop-up without an address
  bar), and Transom's portal path is there: a Wayland session
  (`XDG_SESSION_TYPE=wayland`, `WAYLAND_DISPLAY`), a session bus Chromium
  can use, and a portal backend offering ScreenCast. Otherwise it is
  refused unasked (NotAllowedError), so Chromium's X11 capturer (what J9
  saw, with no picker) is never reached. (Without a session bus address
  Chromium sets it to `disabled:`, and its portal call failed at once: the
  page got a share that ended before its first frame. Programs the
  desktop starts always have the address.)
- **Cancel on the picker** ends the page's track at once (its `ended`
  event), rather than giving NotAllowedError: Alloy hands the page a
  track before the portal asks (Chrome asks with its own picker first).
  Pages treat it as a share the person stopped.
- **The Sharing chip**: while a tab shares, its toolbar shows a yellow
  "Sharing · Stop" chip. Stop ends the page's screen tracks from inside
  its renderer: a render-process handler puts a few lines into every frame
  before its scripts run, keeping the tracks getDisplayMedia returned (and
  their clones) and stopping them with the `ended` event pages listen for.
  They hide under a name chosen at random in each renderer, so a page
  can't take them over (a page that finds the name can only stop its own
  share). The taskbar's Stop ends any share regardless. (As merged, CEF
  ran none of those lines: its `V8Context::eval` evaluates nothing
  without somewhere to put the result and the exception, and none was
  given. Found by the test's check that the page's getDisplayMedia isn't
  the browser's own.)
- **The page's own functions stay changeable** (R16): the lines wrap
  getDisplayMedia and MediaStreamTrack's `stop` and `clone`, and until
  R16 they locked them (not writable, not configurable). Call sites wrap
  those functions too, and in their strict-mode scripts wrapping a
  locked one throws ("Cannot assign to read only property 'stop'"): Meet
  and Teams then sent neither picture nor sound, while receiving both.
  They are now as changeable as Chromium's own; a page that replaces them
  only takes its own clones out of the chip's Stop (the taskbar's Stop
  still ends the share). Only the hidden stopper stays locked.
  `jalousie-call` checks a page wrapping them.
- **The chip goes with the share**, however it ends: the lines write a
  message to the page's console when its last screen track ends (the
  chip's Stop, the taskbar's Stop, a cancelled picker, the page stopping
  its own track); Jalousie then drops the chip and stops whatever screen
  tracks the page still has, so a page writing the message itself can
  only end its own share, never hide one that runs.
- **No camera sign for a share**: CEF reports a screen share as video in
  use, as it does the camera; while a page shares, the camera sign shows
  only if the page was given the camera.
- A tab that shares is never frozen or unloaded; a share ends with its
  page (a reload or another address).
- **The picker says "An app"** for Jalousie (and other programs that
  aren't Flatpak apps): xdg-desktop-portal gives the backend no app id
  for them. The taskbar's sign likewise names the screen only.
- **Whole screens only** from a web page: Chromium asks the portal for
  screens (type 1) for a page's request under Alloy, so the picker offers
  no windows to Jalousie.

## The screenshot tool

Code: `capture/snip.rs`, `ui/snip.slint` (compositor);
`src/transom-desktop/src/screenshot/` and `screenshot_window.rs`,
`ui/screenshot.slint` (transom-screenshot).

- **Print Screen**: every screen as one picture (screens of mixed scale
  keep their own pixels, placed by their positions at the largest scale),
  saved in Pictures\Screenshots and put on the clipboard (image/png), with
  a notification; clicking it opens the markup window.
- **Windows+Shift+S**, or **Snipping Tool** in the start menu (found by
  screenshot, snip or capture; R13: it opens the bar directly, with no
  window of its own): the screens freeze (each read back once into
  memory), dim, and a bar offers **Rectangle**, **Window** and **Full
  screen**, as Windows' Snipping Tool does, plus **Pointer: off/on**,
  **Taskbar: on/off**, **Delay ▾** and **Tips: on/off**. A drag (or a
  click on a window or a screen) takes the picture to the clipboard and
  Pictures\Screenshots, with the notification ("Snip copied to the
  clipboard ... select to mark up and share"). Esc or a right click
  cancels and saves nothing. While choosing, a crosshair shows for a
  rectangle and the window under the pointer is outlined.
- **The order differs from Windows'** (kept from R12 on purpose: the
  maintainer prefers it): the wait comes first, with the screen live; the
  screen freezes when it ends; then the area is chosen on the frozen
  picture, so nothing can close while it is drawn.
- **The delay** (R13: a **Delay ▾** menu of 3, 5 or 10 seconds, in place
  of R12's Wait 3 s and Wait 5 s buttons): the view goes, a countdown
  shows in the corner of the first screen, saying what happens ("Freezing
  in 3... Open your menu now; then choose the area"), taking no input:
  open the menu, hover for the tooltip meanwhile. Then the screens freeze
  again and the view comes back. The countdown is never in the picture
  (captures never include the compositor's views, and it is gone before
  the read-back).
- **Nothing loses focus** (R13): the program under the pointer keeps the
  keyboard while the snip view shows (the view takes its input before any
  program sees it), so a menu or a dialog that closes when its program
  loses focus (Starsworn's report dialog) stays open for a delayed snip.
  Until R13 the keyboard went to nothing while the view showed.
- **The taskbar** (R13): in the picture by default, with its menus, the
  start menu, quick settings and notifications: the screen as it looks.
  **Taskbar: off** leaves the desktop's layers above windows out (the
  wallpaper and windows stay) and takes the screen again at once; the
  switch is remembered (`taskbar = no` in `~/Settings/screenshot.ini`)
  and applies to Print Screen too. Only the bar, its tips and the
  countdown are never in a picture.
- **The bar explains itself** (R13): resting on a button shows what it
  does and what happens next, under the bar; resting on the bar between
  buttons, what the bar is for. The first time the snip view opens, a
  short walk-through in place (a callout under the bar: choosing an area,
  the delay for an open menu, Pointer and Taskbar, what happens after a
  snip), with **Next**, until **Got it**; **Tips: off** on the bar turns
  it and the other tips off (Tips, `desktop.md`). Not for apps' snips
  (the portal), whose bar has their name.
- **The pointer** is left out by default, as on Windows; the bar's switch
  is remembered (`~/Settings/screenshot.ini`, `pointer = yes`) and
  applies to Print Screen too. The pointer's picture is the cursor theme's
  image at the moment of the freeze (a program's own pointer surface isn't
  kept: then it is left out).
- **The file name**: "Screenshot 2026-12-02 143015.png" (the local time),
  " (2)" before the extension when taken.
- **The hand-over**: the compositor writes the pixels into a sealed memory
  file and starts `transom-screenshot save` with it as descriptor 3: no
  picture passes through a file on disc or another program. transom-
  screenshot saves it, holds it on the clipboard through wlr-data-control
  (as wl-copy does, until something else is copied) and shows the
  notification.
- **The markup window** (`transom-screenshot edit FILE`, "Snipping Tool"):
  **Arrow**, **Rectangle**, **Highlighter** (see-through, overlapping
  strokes don't darken), **Text** (Selawik), **Blur**, **Black out** and
  **Pen** (freehand, solid; R16), five colours, **Undo** and **Redo**,
  **Copy** and **Save**. Keys: Ctrl+Z, Ctrl+Y (or Ctrl+Shift+Z), Ctrl+C,
  Ctrl+S, 1 to 7 for the tools, Esc
  closes. Fluent style, following Transom's light or dark theme, as the
  other apps.
- **Redaction is in the pixels**: what is copied or saved is always the
  picture with every mark drawn in (a fresh copy of the original); a black
  box sets every pixel inside to black; **Blur** replaces each 16-pixel
  block by its average colour (a mosaic: nothing of the detail is left to
  recover, where a true blur can be partly undone). The unit tests decode
  the PNG and check that no original pixel survives in a redacted area.
- **Save** starts in Pictures\Screenshots with the snip's own name, so a
  redacted copy replaces the unredacted original (the dialog asks before
  replacing); while a redaction is among the marks the window says that
  the snip as taken stays in its file until saved over. **Copy** replaces
  the clipboard (through `transom-screenshot clip`, which outlives the
  window).
- **Apps** get screenshots only through the Screenshot portal, on the same
  snip view with their name on its bar.
- **Screen recording** (video files) is out of R12: a later item on the
  same path (a stream from the compositor, encoded by GStreamer or FFmpeg,
  both in Transom), with the same picker and sign.

## Security

- Nothing captures without the picker or a screenshot key: the capture
  globals are the portal's alone, sources come only from the person's
  choices, grants are per client and used once.
- The secure prompt and the lock and sign-in screens are never captured:
  streams turn black while they show; screenshots can't be started while
  they show, and the picker and the snip view give way to them (cancelled).
- The picker and the snip view are the compositor's: no app can cover,
  read or click them; they ignore input for their first half second.
- What is shared is always shown (taskbar sign, border) and Stop always
  works.
- Every share asks; nothing is remembered.
- An app sharing the screen, Flatpak or not, sees only its shared node on
  the connection the portal hands it (Transom's WirePlumber rule keeps
  the portal's choice); a Flatpak app's own PipeWire connection, when its
  manifest asks for one, sees no video objects and isn't linked to them;
  bottles have no PipeWire connection, and their sound connection sees no
  video objects (Sandboxes, above).
- **Protected content**: Transom has no protected video path (no HDCP, no
  Widevine-L1 hardware decoding), so there is nothing to hide; a window that
  marks itself protected (a future content-protection protocol) would be
  captured black, as the lock screen is.
- **Not a boundary**: X11 programs can read each other's windows through
  XWayland, as on any X server; the portal path doesn't change that.

## Tests

Unit tests: geometry and pixel formats; the pointer drawn in; the sealed
memory file (read as handed over, from its start); the picker's heading
and line and the picker's and snip view's keys and drag (Slint views);
the portal's options, formats and SPA parameters (parsed back with
libspa); markup, undo, redaction checked through PNG; the screenshot file
name; Jalousie's let-through rules (a session bus too), stopper and
camera sign.

VM tests (`testing.md` has the details; helpers on the test disk:
`clip-png` reads the clipboard's PNG, `png-check` a PNG's size, pixels and
regions; `transom-desktop screencast-probe` is the screen-sharing app,
with `--screenshot`, `--pick-color`, `--camera` and `--direct` for the
other portals and the sandbox checks):

- `screencast`: the portals offered; the picker, Esc; frames the right
  way up with the window's colour; the border and the sign; the app's
  connection sees only its node; idle means no frames, a presenting
  window 5 to 30 a second; the lock screen and the secure prompt black;
  the taskbar's Stop ends it (the session closed, the node gone); a new
  share asks again; the Screenshot portal non-interactive, with no Access
  question; PickColor.
- `screenshot`: Print Screen, the clipboard, the name; the snip view's
  Esc and right click; a rectangle undimmed; a window; the pointer switch;
  Wait 3 s and 5 s without the countdown; the markup tools, Undo and
  Redo, Save over the snip and Copy with the redaction checked pixel by
  pixel.
- `jalousie-share`: a secure page through the picker; Esc; real frames;
  no camera sign; the chip's Stop and the taskbar's Stop.
- `screencast-window` (phase 2): a window shared (Notepad, the picker
  offering windows only): its outline, title bar and all; maximised and
  restored mid-share, the stream follows each size and frames keep
  coming, the border at the screen's edges while maximised; closed, the
  share ends (the app told, the node, the sign and the border gone).
- `screencast-screens` (phase 2): two screens and the light theme: the
  picker light, both screens offered; Screen 2 shared (its own pictures,
  no frames for Screen 1's changes), its border inside its edge and none
  on Screen 1; its mode changed mid-share, the stream follows; the app
  quitting ends the share.
- `flatpak-share`: a Flatpak app's own PipeWire (none; with the socket,
  no video objects and no link to them); its share through the portal and
  its restricted connection; its screenshot through the document store;
  the camera's question; after Allow, the camera itself: the Camera
  portal's connection sees only the webcam (vivid, the kernel's test
  driver: a real V4L2 device whose node WirePlumber's V4L2 monitor makes,
  as for a USB webcam) and the app reads frames from it. What that
  proves: the portal path an app takes to a camera (the question, the
  permission store, WirePlumber's camera node, the restricted connection,
  frames through PipeWire) works end to end; what it doesn't: a real
  webcam's own formats and driver (vivid offers many raw formats; most
  webcams offer YUYV and MJPEG) and Jalousie's camera, which goes through
  Chromium's own capture (`jalousie-media`).
- `bottle-audio`: a running share's node out of a bottle's reach.
- The capture soak: `tools/desktop-soak.sh HOURS capture` keeps the whole
  screen shared for the whole run on top of the usual load; the
  compositor, transom-portal, transom-desktop, PipeWire, WirePlumber and
  xdg-desktop-portal must stay flat, and at the end the stream must still
  be running and its frames still coming (`testing.md`, Soak runs). Phase
  1 ran it for an hour as a smoke check (`roadmap.md`); phase 2 for 3 h
  and then 24 h (below, "How it was built and checked").

## Risks

- **Chromium's portal path under CEF Alloy**: settled, it does
  (`jalousie-share`); Chromium asks for screens only.
- **CEF's OnMediaAccessChange** counts a screen share as video: handled
  (the camera sign shows only for a page given the camera).
- **Driver-specific dmabuf trouble** (niri's black frames, wrong modifiers):
  linear-only dmabufs avoid most; the shm path always works. Implicit sync
  isn't relied on (the compositor waits for the GPU).
- **NVIDIA memory growth** (niri #4729, smithay's per-texture fences): Transom
  uses nouveau today; recheck when the NVIDIA driver comes.
- **pipewire-rs soundness**: confined to transom-portal, with the listener
  order respected; a crash there ends the shares (the app is told), not
  the desktop.
- **The dv6**: shm read-back on r600, and software rendering without the
  firmware pack, may limit frame rates below 30.
- **Bottles reading streams**: closed (bf37e00; `bottle-audio`).
- **Merging with R11**: done (one conflict, in transom-desktop's recipe).

## Steps

| # | Step | Done when | State |
|---|---|---|---|
| S1 | **Capture core and protocols**: transom-capture-v1, ext-image-copy-capture server, shm and dmabuf frames, blackout, sizes, stop | the probe reads the right colour in the VM; frames stop when idle | done, VM-tested (`screencast`); the read-back fixed (pictures were upside down) |
| S2 | **Picker, sign, border, Stop** | picker screenshots; Esc refuses; Stop ends the stream | done, VM-tested (`screencast`, `jalousie-share`; phase 2: `screencast-window`, `screencast-screens`, the light theme too); the picker's buttons fixed; phase 2: the border on a neighbouring screen and off a maximised window's screen fixed, screens named by their model |
| S3 | **Portal backends and PipeWire** (ScreenCast, Screenshot, PickColor; Access) | a Flatpak app and the probe share; OpenPipeWireRemote sees only the node | done, VM-tested (`screencast`, `flatpak-share`); the `version` property, the Access backend and WirePlumber's portal rule fixed; phase 2: a window share is the window's outline, the Camera portal's connection sees only the cameras |
| S4 | **Jalousie** | a local page shares a screen; the chip's Stop ends it | done, VM-tested (`jalousie-share`); CEF's Alloy uses the portal; three Jalousie fixes |
| S5 | **The screenshot tool**: Print Screen, snip view, delay, pointer, markup, redaction, Copy, Save | the screenshot test passes; redaction verified in saved files | done, VM-tested (`screenshot`); Print Screen's hand-over and the markup window's keys fixed |
| S6 | **Bottles' PipeWire restricted**; Flatpak apps' own PipeWire | a bottle or a Flatpak app can't see a share's node | done (bf37e00 for bottles; Flatpak in phase 1), VM-tested (`bottle-audio`, `flatpak-share`). Tiled dmabuf modifiers and cursor metadata: later |
| S7 | **Soak and real hardware**: the capture soak 3 h, then 24 h; the dv6, the M4700, a hybrid laptop | flat memory; sharing works in a real call | phase 2: the 3 h and 24 h capture soaks passed (24 h: 1,303,201 frames, 0 stalls, memory flat); real hardware is the owner's |

## What's left

Phase 2 did what the VM can (below, "How it was built and checked"). Left:

- **Real hardware** (the owner's M4700 next; the dv6 is retired): the
  dmabuf path (the VM has no GPU, so every VM share went through shm):
  frames right, the right way up, no black frames, the compositor's and
  transom-portal's memory flat over a long share; the frame rate and CPU
  while sharing into a real call (Jalousie on meet.jit.si: a screen, then
  the camera); two real screens, of different scale if possible (Print
  Screen's joined picture, sharing the second screen, the border at the
  edge they share, the screens' names on the picker); a hybrid laptop's
  integrated GPU with a program on the discrete one; OBS from Flathub
  (its own PipeWire socket: no other app's share or webcam seen); a real
  webcam through the Camera portal (formats other than vivid's); the snip
  tool's delay with a real menu open.
- **Not covered by a VM test yet**: the picker's half-second arming
  (unit-tested only); PickColor from a Flatpak app; the taskbar's Stop
  with two screens (the tablet's clicks span both screens in the VM, so
  `screencast-screens` ends its share by quitting the app).
- **Later items** (from the design): tiled dmabuf modifiers, cursor
  metadata, "remember for this app", screen recording to a file, naming
  programs that aren't Flatpak apps on the picker.

## How it was built and checked

The branch (8 commits) was written on `r12-screen-sharing` with unit
tests only (compositor 17, desktop 60, Jalousie 29). Phase 1 merged it
into main (2026-12-04), built the image and ran the VM tests above, with
the fixes listed under the steps and in `roadmap.md` ("R12 screen sharing
and the screenshot tool, phase 1"). Unit tests after the merge and fixes:
compositor 17, desktop 66, Jalousie 31.

**Phase 2** (2026-12-04, branch `r12-phase2`), what the VM can do:

- **The 3 h capture soak**, on main's image (the first long run with the
  final WirePlumber rule): passed. The whole screen shared for 3 h on top
  of the desktop load: 155,294 frames (about 14 a second), still coming at
  the end, no sample without new frames (0 stalls in 100), the stream
  alive. Memory after the first quarter's warm-up, then at the end: the
  compositor 156 then 158 MB (its peak, 168 MB, was the first sample),
  transom-portal 15 then 9 MB, PipeWire 8.4 MB, WirePlumber 16.1 MB,
  xdg-desktop-portal 11.7 MB, all flat; open files flat (the compositor
  74 then 77, the others unchanged).
- **The 24 h capture soak** (2026-12-04 13:44 to 2026-12-05 13:46, phase 2
  image): **passed**. 100 samples over 23.8 h: 1,303,201 frames (about 15 a
  second), 0 stalls, still coming at the end; memory available 2284 MB at
  the start and 2321 MB at the end; at the end the compositor 158 MB (as in
  the 3 h run), Xwayland 25 MB, WirePlumber 15 MB; kernel caches small
  (largest radix_tree_node 12 MB). Log: `~/transom-work/debug/capture-soak-24h.log`.
- **New VM tests and what they found** (each fix with its test):
  `screencast-window` (a window's share was its bounding box, 12 pixels
  too big: now its outline; a maximised window's border was off the
  screen on three sides), `screencast-screens` (sharing one of two
  screens drew a stray line on the other; the light picker and a mode
  change mid-share fine), `flatpak-share` with the camera used after
  Allow (the Camera portal's connection saw every node: now only the
  cameras; the probe also had to tell the camera's node what buffers it
  takes). Screens are now named by their model.
- **`jalousie-new-tab-keys`**: its flake was the test's own race (Ctrl
  and the click sent to two devices at once; `testing.md`, "Several input
  devices"), fixed in the test.
- **Regression** on the phase 2 image (`regress.sh`, six streams, beside
  the 24 h soak and another branch's builds; 148 tests with the two new
  ones): 138 passed; of the 10 that failed, 7 passed when rerun
  (`role-freelancer`, `hw-print`, `hw-sound`, `jalousie-media`,
  `jalousie-typing`, `jalousie-find`, `jalousie-new-tab-keys`: waits on a
  busy host), and 3 fail the same way on main's image, so they aren't
  this work: `role-files` (step 14: `transom firewall` lists 4 rules
  "home network only", the test expects 3), `explorer-copy` (step 12b:
  "Idle sleep held off by 1 program" not shown during the copy) and
  `explorer-copy-problems` (step 15: the copy doesn't report
  `COPIED-ok`).

Unit tests after phase 2: compositor 19, desktop 66.

## Sources

Read 2026-12-01.

- Smithay: https://github.com/Smithay/smithay/pull/1902 (ext-image-capture-source and ext-image-copy-capture),
  https://github.com/Smithay/smithay/pull/2008 (Dispatch2), `src/wayland/image_copy_capture/mod.rs` on master; releases on crates.io (0.7.0, 2025-06-24).
- wayland-protocols (Rust) changelog: https://github.com/Smithay/wayland-rs/blob/master/wayland-protocols/CHANGELOG.md (0.32.4: protocols 1.37 with the ext capture protocols).
- niri: https://github.com/niri-wm/niri (`src/screencasting/pw_utils.rs`, `src/dbus/mutter_screen_cast.rs`, `src/protocols/screencopy.rs`, `src/handlers/image_copy_capture.rs`), issues #4729, #4655, #3145, #4393, #4123, #4301, #4587, #3258, #2302; PRs #4554, #4588.
- cosmic-comp: https://github.com/pop-os/cosmic-comp (`src/wayland/handlers/image_copy_capture/`); xdg-desktop-portal-cosmic: https://github.com/pop-os/xdg-desktop-portal-cosmic (`src/screencast_thread.rs`, `src/buffer.rs`, `src/screencast_dialog.rs`, `src/screencast.rs`).
- xdg-desktop-portal-wlr: https://github.com/emersion/xdg-desktop-portal-wlr (releases 0.8.0 to 0.9.0; `src/screencast/pipewire_screencast.c`).
- pipewire-rs: https://gitlab.freedesktop.org/pipewire/pipewire-rs (0.10.1; issues #53, #64, #76, #94, #103, #109, #121, #123, #124); PipeWire's dmabuf negotiation: https://docs.pipewire.org/page_dma_buf.html; module-access: https://docs.pipewire.org/page_module_access.html.
- libwebrtc: https://webrtc.googlesource.com/src/+/main/modules/desktop_capture/linux/wayland/ ; Chromium `content/public/browser/desktop_capture.cc`.
- CEF: `libcef/browser/media_access_query.cc`; https://github.com/chromiumembedded/cef/issues/4053 ; and the CEF 156.0.14 binary itself (contains the ScreenCast portal code, loads libpipewire-0.3.so.0).
- xdg-desktop-portal: https://github.com/flatpak/xdg-desktop-portal (`data/org.freedesktop.impl.portal.ScreenCast.xml`, `data/org.freedesktop.impl.portal.Screenshot.xml`, `src/screen-cast.c`, `doc/portals.conf.rst.in`).
