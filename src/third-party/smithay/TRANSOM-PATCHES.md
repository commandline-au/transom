# Smithay 0.7.0 with Transom's fixes

This is smithay 0.7.0 as published on crates.io (MIT, `LICENSE.txt`), used
by transom-compositor through `[patch.crates-io]` in the workspace
`Cargo.toml`. It carries leak fixes from smithay's master branch that no
release has yet (the newest release, 0.7.0, is from June 2025). Drop this
copy and the patch line when a smithay release has them all (check each
commit below with `git merge-base --is-ancestor COMMIT vX.Y.Z`).

Found by the tenth update's desktop soak (`tools/desktop-soak.sh`,
2026-11-29): the compositor grew about 1 MB a minute while windows came
and went, flat while they only redrew. X11 windows (XWayland) caused it,
about 650 KB each, all on the compositor's heap; Wayland windows didn't.

## Upstream commits applied

| Commit | What it fixes | Why Transom needs it |
|---|---|---|
| 253c1545 | `XWaylandShellState::by_serial` never forgot a surface | Every X11 window's `wl_surface` stayed alive with all its data: the leak found |
| 4e8da008 | The multi-GPU renderer's per-surface textures weren't freed when the surface went | The compositor renders with `MultiRenderer`; with the above, each X11 window's last picture stayed |
| 712d565b | Clipboard and primary-selection devices of programs that exit without destroying them piled up in the seat | Every Wayland program that closes left a few behind |
| 52a47d10 | Imported DRM timeline syncobjs were never destroyed | Vulkan programs import two per swapchain image, every resize; real graphics hardware only |
| d1da9512 | An EGLImage leaked when binding a dmabuf to a texture failed | Error path; on NVIDIA it pins graphics memory |
| 9479cd6c | A pixel-pack buffer leaked on failed screen readbacks | Error path (screenshots, remote desktop) |
| 2800e70e | Texture caches on a second GPU were never cleaned | Laptops with two GPUs; applied by hand (0.7's code differs), the `invalidate_caches` half left out as 0.7 has no such call |

## Transom's own fix on top

253c1545 as upstream wrote it leaks too (smithay master still has it,
2026-11-30): `serial_commit_hook` adds the destruction hook in a branch
that runs at **every commit** of a paired X11 surface, because the pending
serial is never cleared (`XWaylandShellCachedState::commit` copies it). So
each frame an X11 window presented added one more hook to its surface
(a `Hook` with an id in a global set, in the surface's hook list), and
the compositor grew by about 3 MB a minute with a game covered by another
window (`tools/desktop-soak.sh`, found with a heap profiler, 2026-11-30).
`src/wayland/xwayland_shell.rs` now adds the hook only when `by_serial`
didn't already hold this surface, and the hook removes the entry only
while it is still this surface's. Reported upstream as smithay issue
#2310 (2026-11-30): before dropping this copy, check that it is fixed
there (the hook no longer added at every commit).

The window manager no longer writes the root window's `_NET_ACTIVE_WINDOW`
at X `FocusIn`/`FocusOut` (`src/xwayland/xwm/mod.rs`, 2026-12-12). It
wrote the window the event came on, always the root, so for a moment the
root was named active at every focus change; Wine follows that property
and deactivated its window, and a full-screen game just shown minimised
itself (EVE Online, Anno 2070). Transom's compositor writes the property
itself once its keyboard has moved (`shell::x11focus::name_active`).

A window its program unmaps is withdrawn (ICCCM 4.1.4, 2026-12-13): the
window manager deletes its `WM_STATE` at `UnmapNotify`
(`src/xwayland/xwm/mod.rs`), and `X11Surface::set_mapped(false)` writes
WithdrawnState, not IconicState (`src/xwayland/xwm/surface.rs`).
Upstream left `WM_STATE` as it was at unmap (`set_mapped(false)` then
found no frame and wrote nothing). Wine waits for that change before it
shows a hidden window again; a game restoring itself from minimised
(Wine withdraws the window and maps it again) never came back.

Not applied: ee1a3346 (a reference cycle that matters only when the event
loop is dropped, at exit) and 599857c6 (a new `WeakWindow` API; Transom's
taskbar handles hold only a window number, not the window).

## Transom's additions (not upstream fixes)

- **Windows asking for attention** (R12 engine work, 2026-12): the X11
  window manager announces `_NET_WM_STATE_DEMANDS_ATTENTION` in
  `_NET_SUPPORTED` and hands the `_NET_WM_STATE` client message for it to
  a new `XwmHandler::demands_attention_request` (default: ignored), as
  Wine sends it for `FlashWindowEx`; 0.7.0 dropped it. The compositor
  shows it on the window's taskbar button. Keep it (or an upstream
  equivalent) when this copy is dropped.

- **States set before mapping** (after R14, 2026-12-11): on a map request
  the window manager reads the `_NET_WM_STATE` the client wrote itself
  while the window was withdrawn (EWMH: the window manager honours it at
  map) and keeps its full-screen and maximised states
  (`X11Surface::read_initial_net_state`); 0.7.0 ignored them and then
  overwrote the property. Wine makes a game's window full screen that
  way, and Anno 2070 and C&C Remastered opened under the taskbar.
- **`X11Surface::is_input_only`** and **`X11Surface::wine_ex_style`**
  (same day): whether a window is InputOnly (Wine's clip window, which
  the compositor must leave out), and Wine's `_WINE_HWND_EXSTYLE` (for
  `WS_EX_NOACTIVATE`), both asked of the X server when called.
- **`X11Surface::set_iconic`** (same day): writes `WM_STATE` (IconicState
  or NormalState) and leaves the window mapped, for minimising and
  restoring. Wine learns its window was minimised or restored only from
  `WM_STATE`; EVE Online, minimised and shown again, stayed minimised to
  Wine and drew nothing.

## Also changed

`[lints.rust] warnings = "allow"` at the end of `Cargo.toml`: 0.7.0's own
warnings (unused imports) stay quiet, as Cargo quietens them for a crate
from crates.io; Transom's own crates still show theirs.
