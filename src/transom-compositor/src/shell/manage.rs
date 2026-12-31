//! Window management the Windows way: a new window gets the keyboard;
//! minimised windows wait off screen until the taskbar brings them back;
//! maximised windows fill the space the taskbar leaves and restore to their
//! old size; closing a window hands the keyboard to the next one.

use std::cell::Cell;

use smithay::{
    desktop::{layer_map_for_output, space::SpaceElement, WindowSurface},
    output::Output,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel,
    utils::{IsAlive, Logical, Point, Rectangle, Serial, SERIAL_COUNTER},
};

use super::WindowElement;
use crate::{focus::KeyboardFocusTarget, state::Backend, AnvilState};

/// Where a window was before it was maximised or minimised (its whole
/// frame, title bar included).
#[derive(Default)]
pub struct Restore(pub Cell<Option<Rectangle<i32, Logical>>>);

/// Set on a window placed by snapping (its restore geometry is kept).
#[derive(Default)]
pub struct Snapped(pub Cell<bool>);

/// Where a window can be snapped (Windows' Snap): halves, quarters, or
/// maximised (the top edge).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Snap {
    Left,
    Right,
    Top,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Set on a minimised window.
#[derive(Default)]
pub struct Minimized(pub Cell<Option<Point<i32, Logical>>>);

/// Set on a window that wants attention (its taskbar button shows it), until
/// it is activated or stops asking.
#[derive(Default)]
pub struct Attention(pub Cell<bool>);

impl WindowElement {
    pub fn restore_geometry(&self) -> Option<Rectangle<i32, Logical>> {
        self.user_data().get::<Restore>().and_then(|r| r.0.get())
    }

    pub fn save_restore_geometry(&self, geo: Rectangle<i32, Logical>) {
        self.user_data().insert_if_missing(Restore::default);
        self.user_data().get::<Restore>().unwrap().0.set(Some(geo));
    }

    pub fn is_snapped(&self) -> bool {
        self.user_data().get::<Snapped>().is_some_and(|s| s.0.get())
    }

    fn set_snapped(&self, on: bool) {
        self.user_data().insert_if_missing(Snapped::default);
        self.user_data().get::<Snapped>().unwrap().0.set(on);
    }

    pub fn is_minimized(&self) -> bool {
        self.user_data().get::<Minimized>().is_some_and(|m| m.0.get().is_some())
    }

    pub fn wants_attention(&self) -> bool {
        self.user_data().get::<Attention>().is_some_and(|a| a.0.get())
    }

    /// Whether it changed.
    pub fn set_attention_flag(&self, on: bool) -> bool {
        self.user_data().insert_if_missing(Attention::default);
        self.user_data().get::<Attention>().unwrap().0.replace(on) != on
    }
}

impl<BackendData: Backend> AnvilState<BackendData> {
    /// The output a window is on (or the first one).
    pub fn output_of(&self, window: &WindowElement) -> Option<Output> {
        self.space.outputs_for_element(window).first().cloned().or_else(|| self.space.outputs().next().cloned())
    }

    /// The part of an output that windows may fill: all of it except what
    /// the taskbar and other shell surfaces keep for themselves.
    pub fn work_area(&self, output: &Output) -> Rectangle<i32, Logical> {
        let geo = self.space.output_geometry(output).unwrap_or_default();
        let zone = layer_map_for_output(output).non_exclusive_zone();
        Rectangle::new(geo.loc + zone.loc, zone.size)
    }

    /// Raises a window and gives it the keyboard.
    #[track_caller]
    pub fn focus_window(&mut self, window: &WindowElement) {
        tracing::info!(title = %crate::log_cap::title(window.title()), "keyboard: window brought forward by {}", std::panic::Location::caller());
        if window.is_minimized() {
            self.unminimize(window);
            return;
        }
        self.space.raise_element(window, true);
        #[cfg(feature = "xwayland")]
        if let (Some(surface), Some(xwm)) = (window.0.x11_surface(), self.xwm.as_mut()) {
            let _ = xwm.raise_window(surface);
        }
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, Some(KeyboardFocusTarget::from(window.clone())), serial);
        }
        self.redraw();
    }

    /// Gives the keyboard to the top window, or to nobody if none is left.
    #[track_caller]
    pub fn focus_top(&mut self, serial: Serial) {
        tracing::info!("keyboard: to the top window, for {}", std::panic::Location::caller());
        let top = self.space.elements().rev().find(|w| w.alive() && !stays_inactive(w)).cloned();
        match top {
            Some(w) => self.focus_window(&w),
            None => {
                if let Some(keyboard) = self.seat.get_keyboard() {
                    keyboard.set_focus(self, None, serial);
                }
            }
        }
    }

    /// A shell menu that takes the keyboard (the start menu, the clock's
    /// and quick settings' panels: an exclusive layer on top) has it as
    /// soon as it shows. It used to get it only at the next key (the
    /// per-key loop in input_handler), so over a full-screen game the
    /// Windows key left the keyboard on the game, which went on being drawn
    /// alone, the start menu unseen (R14, EVE Online).
    pub fn focus_exclusive_layer(&mut self) {
        use smithay::wayland::{
            compositor::with_states,
            shell::wlr_layer::{KeyboardInteractivity, Layer, LayerSurfaceCachedState},
        };
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        if keyboard.is_grabbed() {
            return;
        }
        let current = keyboard.current_focus();
        for output in self.space.outputs().cloned().collect::<Vec<_>>() {
            let layer = {
                let map = smithay::desktop::layer_map_for_output(&output);
                let found = map
                    .layers()
                    .rev()
                    .find(|l| {
                        with_states(l.wl_surface(), |states| {
                            let d = *states.cached_state.get::<LayerSurfaceCachedState>().current();
                            d.keyboard_interactivity == KeyboardInteractivity::Exclusive && matches!(d.layer, Layer::Top | Layer::Overlay)
                        })
                    })
                    .cloned();
                found
            };
            if let Some(layer) = layer {
                let target = KeyboardFocusTarget::from(layer);
                if current.as_ref() != Some(&target) {
                    keyboard.set_focus(self, Some(target), SERIAL_COUNTER.next_serial());
                }
                return;
            }
        }
    }

    /// The keyboard was on a window that has gone: give it to the next one.
    pub fn fix_focus(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        if keyboard.is_grabbed() {
            return;
        }
        let lost = match keyboard.current_focus() {
            None => false,
            Some(f) => !f.alive(),
        };
        if lost {
            self.focus_top(SERIAL_COUNTER.next_serial());
        }
    }

    pub fn minimize(&mut self, window: &WindowElement) {
        let Some(loc) = self.space.element_location(window) else { return };
        window.user_data().insert_if_missing(Minimized::default);
        window.user_data().get::<Minimized>().unwrap().0.set(Some(loc));
        self.space.unmap_elem(window);
        // X11 programs are told they're hidden (_NET_WM_STATE_HIDDEN), so
        // they can stop drawing until they're back, and minimised (WM_STATE
        // Iconic: Wine knows a window is minimised and restored only by
        // that; EVE Online, shown again without it, stayed minimised to Wine
        // and drew nothing, R14).
        #[cfg(feature = "xwayland")]
        if let Some(x) = window.0.x11_surface() {
            let _ = x.set_suspended(true);
            let _ = x.set_iconic(true);
        }
        self.minimized.push(window.clone());
        self.focus_top(SERIAL_COUNTER.next_serial());
        self.windows_changed();
    }

    pub fn unminimize(&mut self, window: &WindowElement) {
        let Some(loc) = window.user_data().get::<Minimized>().and_then(|m| m.0.take()) else { return };
        self.minimized.retain(|w| w != window);
        #[cfg(feature = "xwayland")]
        if let Some(x) = window.0.x11_surface() {
            let _ = x.set_suspended(false);
            let _ = x.set_iconic(false);
            // A Windows program still minimised in Wine gets the keyboard
            // once Wine has restored it (WS_MINIMIZE gone from its style):
            // activated first, Wine at times minimised it again, as it
            // still wanted (R14, tests/vm/win-game-away.ini).
            if super::x11focus::wine_minimized(x.window_id()) {
                self.space.map_element(window.clone(), loc, true);
                if let Some(xwm) = self.xwm.as_mut() {
                    let _ = xwm.raise_window(x);
                }
                self.windows_changed();
                self.redraw();
                self.focus_when_restored(window.clone(), x.window_id(), 0);
                return;
            }
        }
        self.space.map_element(window.clone(), loc, true);
        self.focus_window(window);
        self.windows_changed();
    }

    /// Gives the window the keyboard once Wine no longer counts it as
    /// minimised, looking every 50 ms for up to a second (then anyway),
    /// unless it was minimised again or went meanwhile.
    #[cfg(feature = "xwayland")]
    fn focus_when_restored(&mut self, window: WindowElement, id: u32, tries: u32) {
        let timer = smithay::reexports::calloop::timer::Timer::from_duration(std::time::Duration::from_millis(50));
        let _ = self.handle.insert_source(timer, move |_, _, data| {
            if window.alive() && !window.is_minimized() && data.space.element_location(&window).is_some() {
                if tries >= 20 || !super::x11focus::wine_minimized(id) {
                    data.focus_window(&window);
                } else {
                    data.focus_when_restored(window.clone(), id, tries + 1);
                }
            }
            smithay::reexports::calloop::timer::TimeoutAction::Drop
        });
    }

    /// A window asks for attention (an X11 program's urgency hint or
    /// `_NET_WM_STATE_DEMANDS_ATTENTION`, Wine's FlashWindow; a Wayland
    /// program's activation request without a fresh input event): its
    /// taskbar button shows it, as Windows flashes a button, and it doesn't
    /// come forward. The window in front isn't marked; activating a window
    /// clears it (`refresh_window_list`).
    pub fn set_attention(&mut self, window: &WindowElement, on: bool) {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus()).is_some_and(|f| f == KeyboardFocusTarget::from(window.clone()));
        if on && focused && !window.is_minimized() {
            return;
        }
        if window.set_attention_flag(on) {
            tracing::info!(title = %crate::log_cap::title(window.title()), on, "window wants attention");
            self.windows_dirty = true;
            self.redraw();
        }
    }

    /// Every window, minimised ones included, in the order they opened.
    pub fn all_windows(&self) -> Vec<WindowElement> {
        self.window_order.iter().filter(|w| w.alive()).cloned().collect()
    }

    /// Fills the work area with a window (keeping its old place for restoring).
    pub fn maximize(&mut self, window: &WindowElement) {
        let Some(output) = self.output_of(window) else { return };
        let area = self.work_area(&output);
        if !window.is_maximized() {
            if let Some(loc) = self.space.element_location(window) {
                window.save_restore_geometry(Rectangle::new(loc, window.geometry().size));
            }
        }
        let offset = window.content_offset();
        match window.0.underlying_surface() {
            WindowSurface::Wayland(t) => {
                t.with_pending_state(|state| {
                    state.states.set(xdg_toplevel::State::Maximized);
                    state.size = Some((area.size.w, area.size.h - offset).into());
                });
                if t.is_initial_configure_sent() {
                    t.send_configure();
                }
            }
            #[cfg(feature = "xwayland")]
            WindowSurface::X11(x) => {
                let _ = x.set_maximized(true);
                let _ = x.configure(Rectangle::new(area.loc + Point::from((0, offset)), (area.size.w, area.size.h - offset).into()));
            }
        }
        self.space.map_element(window.clone(), area.loc, true);
        self.redraw();
    }

    /// Puts a maximised window back where it was.
    pub fn unmaximize(&mut self, window: &WindowElement) {
        window.set_snapped(false);
        let old = window.restore_geometry();
        let offset = window.content_offset();
        match window.0.underlying_surface() {
            WindowSurface::Wayland(t) => {
                t.with_pending_state(|state| {
                    state.states.unset(xdg_toplevel::State::Maximized);
                    state.size = old.map(|g| (g.size.w, g.size.h - offset).into());
                });
                t.send_pending_configure();
            }
            #[cfg(feature = "xwayland")]
            WindowSurface::X11(x) => {
                let _ = x.set_maximized(false);
                if let Some(g) = old {
                    let _ = x.configure(Rectangle::new(g.loc + Point::from((0, offset)), (g.size.w, g.size.h - offset).into()));
                }
            }
        }
        if let Some(g) = old {
            self.space.map_element(window.clone(), g.loc, true);
        }
        self.redraw();
    }

    /// The frame rectangle for a snap position on an output.
    pub fn snap_rect(&self, output: &Output, snap: Snap) -> Rectangle<i32, Logical> {
        let a = self.work_area(output);
        let (hw, hh) = (a.size.w / 2, a.size.h / 2);
        let (x, y, w, h) = match snap {
            Snap::Left => (0, 0, hw, a.size.h),
            Snap::Right => (hw, 0, a.size.w - hw, a.size.h),
            Snap::Top => (0, 0, a.size.w, a.size.h),
            Snap::TopLeft => (0, 0, hw, hh),
            Snap::TopRight => (hw, 0, a.size.w - hw, hh),
            Snap::BottomLeft => (0, hh, hw, a.size.h - hh),
            Snap::BottomRight => (hw, hh, a.size.w - hw, a.size.h - hh),
        };
        Rectangle::new(a.loc + Point::from((x, y)), (w, h).into())
    }

    /// Where a window dragged with the pointer here would snap, if anywhere:
    /// screen edges for halves, corners for quarters, the top to maximise.
    pub fn snap_zone(&self, at: Point<f64, Logical>) -> Option<(Snap, Rectangle<i32, Logical>)> {
        let output = self.space.output_under(at).next().cloned()?;
        let g = self.space.output_geometry(&output)?;
        const EDGE: f64 = 2.0;
        const CORNER: f64 = 48.0;
        let (l, r) = (at.x <= g.loc.x as f64 + EDGE, at.x >= (g.loc.x + g.size.w) as f64 - EDGE);
        let (t, b) = (at.y <= g.loc.y as f64 + CORNER, at.y >= (g.loc.y + g.size.h) as f64 - CORNER - 48.0);
        let snap = match (l, r) {
            (true, _) if t => Snap::TopLeft,
            (true, _) if b => Snap::BottomLeft,
            (true, _) => Snap::Left,
            (_, true) if t => Snap::TopRight,
            (_, true) if b => Snap::BottomRight,
            (_, true) => Snap::Right,
            _ if at.y <= g.loc.y as f64 + EDGE => Snap::Top,
            _ => return None,
        };
        Some((snap, self.snap_rect(&output, snap)))
    }

    /// Puts a window in a snap position (keeping where it was, for restoring).
    pub fn apply_snap(&mut self, window: &WindowElement, snap: Snap, before: Option<Rectangle<i32, Logical>>) {
        if !window.is_maximized() && !window.is_snapped() {
            if let Some(g) = before.or_else(|| self.space.element_location(window).map(|l| Rectangle::new(l, window.geometry().size))) {
                window.save_restore_geometry(g);
            }
        }
        if snap == Snap::Top {
            window.set_snapped(false);
            self.maximize(window);
            return;
        }
        let Some(output) = self.output_of(window) else { return };
        let r = self.snap_rect(&output, snap);
        if window.is_maximized() {
            // Leaves the maximised state without going back to the old size.
            if let WindowSurface::Wayland(t) = window.0.underlying_surface() {
                t.with_pending_state(|s| s.states.unset(xdg_toplevel::State::Maximized));
            }
            #[cfg(feature = "xwayland")]
            if let Some(x) = window.0.x11_surface() {
                let _ = x.set_maximized(false);
            }
        }
        self.place(window, r);
        window.set_snapped(true);
    }

    /// Gives a window this frame rectangle (title bar included).
    pub fn place(&mut self, window: &WindowElement, r: Rectangle<i32, Logical>) {
        let offset = window.content_offset();
        let content: smithay::utils::Size<i32, Logical> = (r.size.w, (r.size.h - offset).max(1)).into();
        match window.0.underlying_surface() {
            WindowSurface::Wayland(t) => {
                t.with_pending_state(|s| s.size = Some(content));
                if t.is_initial_configure_sent() {
                    t.send_pending_configure();
                }
            }
            #[cfg(feature = "xwayland")]
            WindowSurface::X11(x) => {
                let _ = x.configure(Rectangle::new(r.loc + Point::from((0, offset)), content));
            }
        }
        self.space.map_element(window.clone(), r.loc, true);
        self.redraw();
    }

    /// Dragging a maximised or snapped window: it takes its old size again,
    /// with the pointer at the same place along its title bar. Returns its
    /// new location.
    pub fn restore_for_drag(&mut self, window: &WindowElement, pointer: Point<f64, Logical>) -> Point<i32, Logical> {
        let now = self.space.element_location(window).map(|l| Rectangle::new(l, window.geometry().size));
        let old = window.restore_geometry().unwrap_or_else(|| Rectangle::new((0, 0).into(), (800, 600).into()));
        let frac = now.map_or(0.5, |n| ((pointer.x - n.loc.x as f64) / n.size.w.max(1) as f64).clamp(0.0, 1.0));
        let loc: Point<i32, Logical> = ((pointer.x - frac * old.size.w as f64) as i32, (pointer.y - (window.content_offset() / 2) as f64) as i32).into();
        if let WindowSurface::Wayland(t) = window.0.underlying_surface() {
            t.with_pending_state(|s| s.states.unset(xdg_toplevel::State::Maximized));
        }
        #[cfg(feature = "xwayland")]
        if let Some(x) = window.0.x11_surface() {
            let _ = x.set_maximized(false);
        }
        window.set_snapped(false);
        self.place(window, Rectangle::new(loc, old.size));
        loc
    }

    /// Windows+arrows: left and right halves; up maximises; down restores
    /// (or minimises a window that isn't maximised or snapped).
    pub fn snap_key(&mut self, dir: char) {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let Some(w) = self.window_order.iter().find(|w| Some(KeyboardFocusTarget::from((*w).clone())) == focused).cloned() else { return };
        match dir {
            'l' => self.apply_snap(&w, Snap::Left, None),
            'r' => self.apply_snap(&w, Snap::Right, None),
            'u' => self.apply_snap(&w, Snap::Top, None),
            _ => {
                if w.is_maximized() {
                    self.unmaximize(&w);
                } else if w.is_snapped() {
                    w.set_snapped(false);
                    if let Some(g) = w.restore_geometry() {
                        self.place(&w, g);
                    }
                } else {
                    self.minimize(&w);
                }
            }
        }
    }

    /// Dragging the band around a window resizes it from that edge.
    pub fn start_resize(&mut self, window: &WindowElement, edges: super::ResizeEdge, serial: Serial) {
        use smithay::input::pointer::Focus;
        use smithay::wayland::compositor::with_states;
        let Some(start_data) = self.pointer.grab_start_data() else { return };
        let Some(loc) = self.space.element_location(window) else { return };
        let size = window.geometry().size;
        if let Some(surface) = window.wl_surface() {
            with_states(&surface, |states| {
                if let Some(d) = states.data_map.get::<std::cell::RefCell<super::SurfaceData>>() {
                    d.borrow_mut().resize_state = super::ResizeState::Resizing(super::ResizeData { edges, initial_window_location: loc, initial_window_size: size });
                }
            });
        }
        let grab = super::PointerResizeSurfaceGrab { start_data, window: window.clone(), edges, initial_window_location: loc, initial_window_size: size, last_window_size: size };
        let pointer = self.pointer.clone();
        pointer.set_grab(self, grab, serial, Focus::Clear);
    }

    /// A Windows shortcut (input_handler.rs).
    pub fn desktop_action(&mut self, a: crate::input_handler::DesktopAction) {
        use crate::input_handler::DesktopAction;
        // A kiosk (R13): none of the desktop's keys, only the way out.
        if crate::input_handler::kiosk() {
            if matches!(a, DesktopAction::KioskExit) {
                self.launch("transom", &["kiosk", "exit"]);
            }
            return;
        }
        match a {
            DesktopAction::KioskExit => {}
            DesktopAction::Shell(name) => {
                if !self.shell_action(name) {
                    tracing::info!(name, "no desktop shell is running for this key");
                }
            }
            DesktopAction::Launch(program) => self.launch(program, &[]),
            DesktopAction::ShowDesktop => self.show_desktop(),
            DesktopAction::Lock => self.lock_screen(),
            DesktopAction::Snap(d) => self.snap_key(d),
            DesktopAction::Switch(back) => self.open_switcher(false, back),
            DesktopAction::TaskView => self.open_switcher(true, false),
            DesktopAction::PrintScreen => self.print_screen(),
            DesktopAction::Snip => self.snip_key(),
            DesktopAction::CloseWindow => {
                let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
                let w = self.window_order.iter().find(|w| Some(KeyboardFocusTarget::from((*w).clone())) == focused).cloned();
                if let Some(w) = w {
                    super::ssd::close(&w);
                }
            }
        }
    }

    /// As `launch`, with `fd` as the program's descriptor 3 (a screenshot's
    /// pixels for transom-screenshot, capture/snip.rs).
    pub fn launch_with_fd(&mut self, program: &str, args: &[&str], fd: std::os::fd::OwnedFd) {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new(program);
        c.args(args).stdin(std::process::Stdio::null());
        child_env(&mut c);
        if let Some(s) = &self.socket_name {
            c.env("WAYLAND_DISPLAY", s);
        }
        #[cfg(feature = "xwayland")]
        if let Some(d) = self.xdisplay {
            c.env("DISPLAY", format!(":{d}"));
        }
        let raw = fd.as_raw_fd();
        unsafe {
            c.pre_exec(move || {
                libc::setsid();
                // dup2 leaves the copy without close-on-exec.
                if libc::dup2(raw, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        match c.spawn() {
            Ok(mut child) => {
                drop(fd);
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => tracing::warn!(program, "can't start: {e}"),
        }
    }

    /// Starts a program in this session, detached, with the session's
    /// Wayland and X11 displays.
    pub fn launch(&mut self, program: &str, args: &[&str]) {
        let mut c = self.command(program, args);
        match c.spawn() {
            Ok(mut child) => {
                // Reaped in the background so it never lingers as a zombie.
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => tracing::warn!(program, "can't start: {e}"),
        }
    }

    /// A program as the desktop starts it (`launch`): the session's
    /// environment and display, in a session of its own. For one whose end
    /// is waited for (the accessibility shortcuts' question).
    pub fn command(&self, program: &str, args: &[&str]) -> std::process::Command {
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new(program);
        c.args(args).stdin(std::process::Stdio::null());
        child_env(&mut c);
        if let Some(s) = &self.socket_name {
            c.env("WAYLAND_DISPLAY", s);
        }
        #[cfg(feature = "xwayland")]
        if let Some(d) = self.xdisplay {
            c.env("DISPLAY", format!(":{d}"));
        }
        unsafe {
            c.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        c
    }

    /// A desktop session's helpers: the user's standard folders, the
    /// session message bus, then the shell.
    pub fn start_session(&mut self) {
        if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
            for f in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "Settings"] {
                let _ = std::fs::create_dir_all(home.join(f));
            }
        }
        self.start_session_bus();
        self.register_prompt();
        self.start_sound();
        self.start_shell();
    }

    /// The session's sound and video server: PipeWire, its session manager
    /// WirePlumber, and the PulseAudio-compatible server most programs and
    /// games use. Each is started again if it stops, like the shell.
    pub(crate) fn start_sound(&mut self) {
        if !std::path::Path::new("/usr/bin/pipewire").exists() || std::env::var_os("TRANSOM_NO_SOUND").is_some() {
            return;
        }
        self.start_helper("pipewire", &[]);
        // The others connect to PipeWire's socket, so give it a moment.
        if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
            let sock = std::path::Path::new(&rt).join("pipewire-0");
            for _ in 0..40 {
                if sock.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        self.start_helper("wireplumber", &[]);
        self.start_helper("pipewire-pulse", &[]);
    }

    /// Starts a session helper from /usr/bin and starts it again whenever it
    /// stops, unless it fails five times within a minute (then it is logged
    /// and left stopped).
    pub fn start_helper(&mut self, name: &'static str, args: &'static [&'static str]) {
        use smithay::reexports::calloop::channel;
        let mut c = std::process::Command::new(format!("/usr/bin/{name}"));
        c.args(args).stdin(std::process::Stdio::null());
        child_env(&mut c);
        if let Some(s) = &self.socket_name {
            c.env("WAYLAND_DISPLAY", s);
        }
        let mut child = match c.spawn() {
            Ok(child) => child,
            Err(e) => {
                tracing::warn!(name, "can't start: {e}");
                return;
            }
        };
        tracing::info!(name, pid = child.id(), "session helper started");
        let (tx, rx) = channel::channel::<String>();
        std::thread::spawn(move || {
            let status = child.wait().map(|s| s.to_string()).unwrap_or_else(|e| e.to_string());
            let _ = tx.send(status);
        });
        let _ = self.handle.insert_source(rx, move |event, _, data| {
            let channel::Event::Msg(status) = event else { return };
            if !data.running.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let now = std::time::Instant::now();
            let fails = data.helper_failures.entry(name).or_default();
            fails.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(60));
            fails.push(now);
            if fails.len() >= 5 {
                tracing::error!(name, "stopped ({status}) five times in a minute; it is left stopped");
                return;
            }
            tracing::warn!(name, "stopped ({status}); starting it again");
            let timer = smithay::reexports::calloop::timer::Timer::from_duration(std::time::Duration::from_secs(1));
            let _ = data.handle.insert_source(timer, move |_, _, data| {
                data.start_helper(name, args);
                smithay::reexports::calloop::timer::TimeoutAction::Drop
            });
        });
    }

    /// The session's D-Bus (notifications, tray icons, apps that need it),
    /// at DBUS_SESSION_BUS_ADDRESS, which transom-login sets. It lives as
    /// long as the session; transom-login stops it with the rest.
    pub(crate) fn start_session_bus(&mut self) {
        let Ok(addr) = std::env::var("DBUS_SESSION_BUS_ADDRESS") else { return };
        let Some(path) = addr.strip_prefix("unix:path=") else { return };
        if std::path::Path::new(path).exists() {
            // a bus that answers is this session's already; a socket nobody
            // answers on was left by an earlier session's bus (stopped when
            // its person signed out): without this, signing in again left the
            // session with no bus at all (Flatpak apps didn't start, 2026-11-26)
            if std::os::unix::net::UnixStream::connect(path).is_ok() {
                return;
            }
            tracing::info!(path, "removing a session bus socket nothing answers on (left by an earlier session)");
            let _ = std::fs::remove_file(path);
        }
        let r = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--nosyslog", &format!("--address={addr}")])
            .stdin(std::process::Stdio::null())
            .spawn();
        match r {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                // The shell needs it as soon as it starts.
                for _ in 0..40 {
                    if std::path::Path::new(path).exists() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            Err(e) => tracing::warn!("can't start the session bus: {e}"),
        }
    }

    /// Starts the desktop shell (taskbar, start menu), and starts it again
    /// if it stops: a fault in the shell never takes the windows with it.
    /// Five failures within a minute and it is left stopped (and logged).
    /// TRANSOM_SHELL names another program; TRANSOM_NO_SHELL leaves it out.
    pub fn start_shell(&mut self) {
        use smithay::reexports::calloop::channel;
        if std::env::var_os("TRANSOM_NO_SHELL").is_some() {
            return;
        }
        let program = std::env::var("TRANSOM_SHELL").unwrap_or_else(|_| "transom-shell".into());
        let mut c = std::process::Command::new(&program);
        c.stdin(std::process::Stdio::null());
        child_env(&mut c);
        if let Some(s) = &self.socket_name {
            c.env("WAYLAND_DISPLAY", s);
        }
        let mut child = match c.spawn() {
            Ok(child) => child,
            Err(e) => {
                tracing::warn!(program, "can't start the desktop shell: {e}");
                return;
            }
        };
        tracing::info!(program, pid = child.id(), "desktop shell started");
        let (tx, rx) = channel::channel::<String>();
        std::thread::spawn(move || {
            let status = child.wait().map(|s| s.to_string()).unwrap_or_else(|e| e.to_string());
            let _ = tx.send(status);
        });
        let _ = self.handle.insert_source(rx, |event, _, data| {
            let channel::Event::Msg(status) = event else { return };
            if !data.running.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let now = std::time::Instant::now();
            data.shell_failures.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(60));
            data.shell_failures.push(now);
            if data.shell_failures.len() >= 5 {
                tracing::error!("the desktop shell stopped ({status}) five times in a minute; it is left stopped");
                return;
            }
            tracing::warn!("the desktop shell stopped ({status}); starting it again");
            let timer = smithay::reexports::calloop::timer::Timer::from_duration(std::time::Duration::from_secs(1));
            let _ = data.handle.insert_source(timer, |_, _, data| {
                data.start_shell();
                smithay::reexports::calloop::timer::TimeoutAction::Drop
            });
        });
    }

    /// A window opened, closed, or changed its title or state: the taskbar
    /// is told (see foreign.rs).
    pub fn windows_changed(&mut self) {
        self.window_order.retain(|w| w.alive());
        self.minimized.retain(|w| w.alive());
        self.windows_dirty = true;
        self.refresh_pointer_focus();
        self.redraw();
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        crate::focus::note_focus(focus.as_ref(), false);
    }

    /// A window appeared, closed or was minimised under a pointer that
    /// didn't move: the pointer is told what is under it now, so the next
    /// click goes there (before, clicks went nowhere until the mouse moved).
    pub fn refresh_pointer_focus(&mut self) {
        // (The compositor's own screens, sign-in, lock and the secure
        // prompt, keep the pointer while they are up.)
        if self.screen.is_some() || self.prompt.is_some() {
            return;
        }
        let pointer = self.pointer.clone();
        if pointer.is_grabbed() {
            return;
        }
        let location = pointer.current_location();
        let under = self.surface_under(location);
        let same = match (&under, pointer.current_focus()) {
            (Some((target, _)), Some(focus)) => *target == focus,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let time = self.clock.now().as_millis();
        pointer.motion(self, under, &smithay::input::pointer::MotionEvent { location, serial: SERIAL_COUNTER.next_serial(), time });
        pointer.frame(self);
    }
}

/// What programs started from the compositor shouldn't inherit: its own
/// single-threaded software-rendering setting (see main.rs).
pub(crate) fn child_env(c: &mut std::process::Command) {
    if std::env::var_os("TRANSOM_LP_SET").is_some() {
        c.env_remove("LP_NUM_THREADS").env_remove("TRANSOM_LP_SET");
    }
}

/// Marks a window that is never activated: a Windows program's
/// `WS_EX_NOACTIVATE` window (R14: the small window with the game's icon a
/// Steam or Ubisoft helper shows over Anno 2070 took the keyboard, and the
/// game, losing it, minimised itself at its first screen).
pub struct NoActivate;

/// A window that never takes the keyboard by itself: an override-redirect
/// one (menus, tooltips) or a `NoActivate` one. It isn't given the keyboard
/// as the top window, and doesn't end a full-screen window's being on top.
pub fn stays_inactive(w: &WindowElement) -> bool {
    is_override_redirect(w) || w.user_data().get::<NoActivate>().is_some()
}

/// A layer surface (the shell's menus) has the keyboard (focus_changed).
pub static SHELL_HAS_KEYBOARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The full-screen window on a screen while it is the top window there: it
/// is drawn alone, and takes every click and move on that screen. Once
/// another window is brought above it (Alt+Tab to File Explorer over a
/// game, 2026-11-26), everything is drawn as usual, the full-screen window
/// under the rest, and the pointer goes to what is drawn where it is (R14:
/// it went to the game under the window, taskbar and start menu in front,
/// which took no clicks). Pop-ups and menus don't count, nor windows that
/// are never activated (a Windows program's WS_EX_NOACTIVATE window, R14):
/// they stay hidden under the game, as under a game in exclusive full
/// screen on Windows.
///
/// While the shell has the keyboard (the start menu, search, quick
/// settings, opened with the Windows key over a game), nothing is alone:
/// they show over it, as on Windows over a borderless full-screen game.
pub fn fullscreen_on_top(space: &smithay::desktop::Space<WindowElement>, output: &smithay::output::Output) -> Option<WindowElement> {
    if SHELL_HAS_KEYBOARD.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let top = space.elements_for_output(output).filter(|e| !stays_inactive(e)).last().cloned();
    let full = output.user_data().get::<super::FullscreenSurface>().and_then(|f| f.get());
    // (Not while it is minimised: with no other window left, a minimised
    // full-screen game took the clicks meant for the taskbar, its own
    // button included, R14 patch 4, tests/vm/win-game-iconic.ini.)
    let alone = full.clone().filter(|w| !w.is_minimized() && top.as_ref().is_none_or(|t| t == w));
    // (Diagnostics, R14: a game under the taskbar. Once each time it
    // changes.)
    if let Some(w) = &full {
        static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let line = match (&alone, &top) {
            (Some(_), _) => format!("full-screen window {:?} drawn alone on {}", w.title(), output.name()),
            (None, Some(t)) => format!("full-screen window {:?} not alone on {}: {:?} is above it", w.title(), output.name(), t.title()),
            (None, None) => String::new(),
        };
        let mut last = LAST.lock().unwrap();
        if *last != line {
            tracing::info!("{line}");
            *last = line;
        }
    }
    alone
}

pub fn is_override_redirect(_w: &WindowElement) -> bool {
    #[cfg(feature = "xwayland")]
    if let Some(x) = _w.0.x11_surface() {
        return x.is_override_redirect();
    }
    false
}
