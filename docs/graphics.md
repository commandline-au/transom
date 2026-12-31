# Graphics and the compositor

Roadmap step 6; design 4.1, 4.2 and 6. This is the layer under the desktop:
GPU drivers, the compositor that puts windows on screen, and XWayland for
X11 programs. The desktop shell (taskbar, start menu) arrives in step 7.

## The pieces

| Piece | What it does |
|---|---|
| **Mesa** | OpenGL and Vulkan drivers for AMD, Intel, NVIDIA (open drivers) and VMs, plus software rendering |
| **libglvnd** | `libGL`, `libEGL`, `libGLESv2`: lets programs use whichever driver the GPU needs |
| **Vulkan loader** | `libvulkan`: finds the Vulkan drivers |
| **seatd** | Hands the screen and input devices to the signed-in user's compositor (the `seatd` service; members of the `seat` group) |
| **libinput** | Keyboards, mice and touchpads |
| **transom-compositor** | The Wayland compositor: draws the windows and passes input to them |
| **XWayland** | Runs X11 programs inside the compositor; started by it |

## Drivers

| Graphics | OpenGL | Vulkan |
|---|---|---|
| AMD Radeon HD 7000 and newer (GCN, RDNA) | radeonsi | RADV |
| AMD Radeon HD 2000–6000 (TeraScale; the dv6 test laptop) | r600 | none |
| AMD Radeon 9500–X1950 | r300 | none |
| Intel Broadwell (2014) and newer | iris | ANV |
| Intel Gen4–Haswell (the Acer's HD 4600) | crocus | hasvk (incomplete) |
| Intel GMA 900–3150 (old netbooks) | i915 | none |
| NVIDIA GeForce GTX 750 and newer, with the non-free firmware pack | NVIDIA's own (580 branch) | NVIDIA's own |
| NVIDIA, older cards or without the pack (open driver) | nouveau | NVK |
| VirtualBox / VMware | svga | none |
| QEMU virtio-gpu with 3D | virgl | Venus |
| No working driver | llvmpipe (software) | lavapipe (software) |

`device-select`, a Vulkan layer, lets a program choose the GPU on
computers with two (see design 4.4).

**Quirks and limits**

- **Software rendering is slow but always works.** When a GPU has no
  working driver (no driver for it, or its firmware is missing, as on the
  dv6 without the firmware pack), Mesa draws with the processor (llvmpipe,
  `kms_swrast`). The desktop is usable; games are not.
- **NVIDIA's own driver** comes in the non-free firmware pack (from R12;
  `hardware.md`, *The NVIDIA driver*, design 4.2). Without the pack, with
  basic graphics, for Kepler and older cards, or if it fails, NVIDIA cards
  use nouveau and NVK, which are slow on older cards.
- **No video decoding by the GPU yet** (VA-API needs libva, which comes
  later). Video plays, decoded by the processor.
- **No OpenCL** (Mesa's rusticl isn't built).
- The Intel Vulkan driver for Haswell and older (hasvk) is incomplete, so
  DirectX through DXVK doesn't work on those GPUs (design 4.2).

## The compositor

`transom-compositor` began as Smithay's example compositor "anvil" (MIT
licence; `LICENSE-smithay-anvil.txt`) and is being reshaped into the
Transom desktop. It:

- runs on the computer's own screens (DRM/KMS) and input devices
  (libinput), with access through seatd;
- shows Wayland programs and, through XWayland, X11 programs;
- gives full-screen programs **direct scan-out** where the hardware allows:
  their frames go straight to the screen without being composed;
- writes `$XDG_RUNTIME_DIR/transom-session.env` (`WAYLAND_DISPLAY` and
  `DISPLAY`), so programs started elsewhere can find the session.

Since step 7 transom-login starts it as the desktop session (see
`desktop.md`). From a text console in the same account, programs can use
that session:

```
. "$XDG_RUNTIME_DIR/transom-session.env"
some-program &
```

| Keys | Action |
|---|---|
| Ctrl+Alt+Backspace | ends the compositor |
| Ctrl+Alt+F1 … F12 | switches to a text console |

**Quirks and limits (step 6)**

- **New windows:** an X11 window opens centred; a Wayland window opens with
  its corner an eighth of the way into the screen (its size isn't known
  until its first frame). Both get the keyboard at once.
- **Title bars:** X11 windows without their own, and Wayland programs that
  ask for one (xdg-decoration), get the compositor's Windows 11 title bar.
  Other Wayland programs draw their own. X11 programs that draw their own
  (Jalousie) can ask to be minimised; a minimised X11 window is told it is
  hidden (`_NET_WM_STATE_HIDDEN`), so it can stop drawing until it is back.
- **The screen is redrawn only when something changes.** With nothing
  happening, the compositor sleeps (design 9); anvil, which it came from,
  checked for changes every frame.
- **With software rendering, the compositor draws on one processor core.**
  The display can't signal when Mesa's multi-threaded software renderer has
  finished a frame, so it would show half-drawn frames. Programs
  themselves still use all cores.
- **Monitor names** show as "Unknown" with the connector name (such as
  `Virtual-1`), because reading the monitor's own description (EDID) needs
  a newer binding to libdisplay-info than Smithay's.
- Settings that affect the compositor are environment variables for now:
  `TRANSOM_DRM_DEVICE` (which GPU draws), `TRANSOM_DISABLE_DIRECT_SCANOUT`,
  `TRANSOM_DISABLE_10BIT`, `TRANSOM_XWAYLAND_SCALE`. They move into
  `system.ini` with the desktop settings.
- **Needs the `seat` group.** Every user account is in it. seatd gives
  the screen to the compositor of whoever started it, so only one desktop
  runs at a time (design 3.5).

## Size

Mesa needs LLVM at run time (`libLLVM`, about 150 MB uncompressed) for
software rendering and AMD shader compiling. In the compressed system image
it is a large part of the graphics stack. Clang, built with LLVM, is used
only while Mesa is built and isn't shipped.
