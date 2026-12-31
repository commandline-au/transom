//! What the desktop shell sees and controls: the window list for the
//! taskbar (the standard wlr-foreign-toplevel-management protocol) and
//! transom_shell_v1 (keys the shell answers, signing out, locking).
//!
//! Only the shell may bind either: a client counts as the shell when its
//! program is Transom's desktop binary started as `transom-shell` (checked
//! from the socket's peer credentials when it connects).

use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering};

use smithay::{
    reexports::{
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
        },
        wayland_server::{backend::ObjectId, Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
    },
    utils::IsAlive,
};
use transom_protocols::server::transom_shell_v1::{self, TransomShellV1};

use crate::{
    shell::{ssd, WindowElement},
    state::{AnvilState, Backend, ClientState},
};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Transom's own value in a window's states (wlr-foreign-toplevel has no
/// such state): the window wants attention. Only Transom's shell binds the
/// window list (`can_view`), and it knows the value
/// (transom-desktop shell/toplevels.rs).
pub const STATE_ATTENTION: u32 = 0x5452_0001;

/// A window's id for the protocols (kept in its user data).
pub struct WindowId(pub u64);

impl WindowElement {
    pub fn id(&self) -> u64 {
        self.user_data().insert_if_missing(|| WindowId(NEXT_ID.fetch_add(1, Ordering::Relaxed)));
        self.user_data().get::<WindowId>().unwrap().0
    }
}

pub struct HandleData {
    pub window: u64,
}

struct Tracked {
    window: WindowElement,
    /// One handle per bound manager.
    handles: Vec<(ObjectId, ZwlrForeignToplevelHandleV1)>,
    sent: Option<(String, String, Vec<u32>)>,
}

#[derive(Default)]
pub struct ShellState {
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    shells: Vec<TransomShellV1>,
    tracked: Vec<Tracked>,
    focused: Option<u64>,
}

impl std::fmt::Debug for ShellState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellState").field("managers", &self.managers.len()).field("windows", &self.tracked.len()).finish()
    }
}

/// Whether the program on the other end of a new connection is the shell.
pub fn is_shell_stream(stream: &std::os::unix::net::UnixStream) -> bool {
    stream_program_is(stream, "transom-shell")
}

/// Whether the program on the other end of a new connection is Transom's
/// desktop binary started under `name` (transom-shell, transom-portal).
pub fn stream_program_is(stream: &std::os::unix::net::UnixStream, name: &str) -> bool {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if r != 0 {
        return false;
    }
    let comm = std::fs::read_to_string(format!("/proc/{}/comm", cred.pid)).unwrap_or_default();
    let exe = std::fs::read_link(format!("/proc/{}/exe", cred.pid)).unwrap_or_default();
    if comm.trim() != name {
        return false;
    }
    // The installed shell, from the verified system image. A compositor
    // being tried out by hand (not /usr/bin) also accepts its own build.
    if exe == std::path::Path::new("/usr/bin/transom-desktop") {
        return true;
    }
    let own = std::env::current_exe().unwrap_or_default();
    own != std::path::Path::new("/usr/bin/transom-compositor") && exe.file_name().is_some_and(|n| n == "transom-desktop")
}

fn client_is_shell(client: &Client) -> bool {
    client.get_data::<ClientState>().is_some_and(|c| c.is_shell)
}

pub fn init<B: Backend + 'static>(dh: &DisplayHandle) {
    dh.create_global::<AnvilState<B>, ZwlrForeignToplevelManagerV1, _>(3, ());
    dh.create_global::<AnvilState<B>, TransomShellV1, _>(1, ());
}

impl<B: Backend + 'static> GlobalDispatch<ZwlrForeignToplevelManagerV1, ()> for AnvilState<B> {
    fn bind(state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<ZwlrForeignToplevelManagerV1>, _: &(), init: &mut DataInit<'_, Self>) {
        let m = init.init(resource, ());
        state.shell_state.managers.push(m);
        state.windows_dirty = true;
    }
    fn can_view(client: Client, _: &()) -> bool {
        client_is_shell(&client)
    }
}

impl<B: Backend + 'static> Dispatch<ZwlrForeignToplevelManagerV1, ()> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, m: &ZwlrForeignToplevelManagerV1, request: zwlr_foreign_toplevel_manager_v1::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            m.finished();
            state.shell_state.managers.retain(|x| x != m);
        }
    }
    fn destroyed(state: &mut Self, _: smithay::reexports::wayland_server::backend::ClientId, m: &ZwlrForeignToplevelManagerV1, _: &()) {
        state.shell_state.managers.retain(|x| x != m);
    }
}

impl<B: Backend + 'static> Dispatch<ZwlrForeignToplevelHandleV1, HandleData> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, h: &ZwlrForeignToplevelHandleV1, request: zwlr_foreign_toplevel_handle_v1::Request, data: &HandleData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        use zwlr_foreign_toplevel_handle_v1::Request;
        let Some(w) = state.all_windows().into_iter().find(|w| w.id() == data.window) else { return };
        match request {
            Request::Activate { .. } => state.focus_window(&w),
            Request::SetMinimized => state.minimize(&w),
            Request::UnsetMinimized => state.unminimize(&w),
            Request::SetMaximized => state.maximize(&w),
            Request::UnsetMaximized => state.unmaximize(&w),
            Request::Close => ssd::close(&w),
            Request::Destroy => {
                for t in &mut state.shell_state.tracked {
                    t.handles.retain(|(_, x)| x != h);
                }
            }
            _ => {}
        }
        state.windows_dirty = true;
    }
}

impl<B: Backend + 'static> GlobalDispatch<TransomShellV1, ()> for AnvilState<B> {
    fn bind(state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<TransomShellV1>, _: &(), init: &mut DataInit<'_, Self>) {
        let s = init.init(resource, ());
        state.shell_state.shells.push(s);
    }
    fn can_view(client: Client, _: &()) -> bool {
        client_is_shell(&client)
    }
}

impl<B: Backend + 'static> Dispatch<TransomShellV1, ()> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, s: &TransomShellV1, request: transom_shell_v1::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        use transom_shell_v1::Request;
        match request {
            Request::SignOut => {
                tracing::info!("signing out (asked by the shell)");
                state.running.store(false, Ordering::SeqCst);
            }
            Request::Lock => state.lock_screen(),
            Request::ShowDesktop => state.show_desktop(),
            Request::Snip => state.snip_key(),
            Request::Launching => state.launching(),
            Request::Paste => state.paste_soon(),
            Request::Alarm { text, snooze } => state.screen_alarm(text, snooze != 0),
            Request::Destroy => state.shell_state.shells.retain(|x| x != s),
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, _: smithay::reexports::wayland_server::backend::ClientId, s: &TransomShellV1, _: &()) {
        state.shell_state.shells.retain(|x| x != s);
    }
}

impl<B: Backend + 'static> AnvilState<B> {
    /// The lock screen's answer to a ringing alarm, to the shell.
    pub fn alarm_answer(&self, answer: &str) {
        for s in &self.shell_state.shells {
            s.alarm_answer(answer.to_string());
        }
    }

    /// Ctrl+V for the window with the keyboard, once the shell's panel that
    /// asked has closed and the keyboard is back with that window (R15:
    /// clipboard history and the emoji panel).
    pub fn paste_soon(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let _ = self.handle.insert_source(Timer::from_duration(std::time::Duration::from_millis(150)), |_, _, state| {
            state.paste_now();
            TimeoutAction::Drop
        });
    }

    fn paste_now(&mut self) {
        use smithay::backend::input::KeyState;
        use smithay::input::keyboard::{FilterResult, Keycode, Keysym};
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        // The keys that type Control and v in the layout in use (v moves on
        // Dvorak and others); the US positions if not found.
        let (ctrl, v) = keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().unwrap();
            let layout = xkb.active_layout().0;
            // Safety: the keymap isn't kept beyond this call.
            let keymap = unsafe { xkb.keymap() };
            let mut ctrl = None;
            let mut v = None;
            keymap.key_for_each(|km, k| {
                let syms = km.key_get_syms_by_level(k, layout, 0);
                if ctrl.is_none() && syms.contains(&Keysym::Control_L) {
                    ctrl = Some(k);
                }
                if v.is_none() && syms.contains(&Keysym::v) {
                    v = Some(k);
                }
            });
            (ctrl.unwrap_or(Keycode::new(37)), v.unwrap_or(Keycode::new(55)))
        });
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        let time = (ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000) as u32;
        tracing::info!("paste: Ctrl+V for the window with the keyboard (asked by the shell)");
        for (code, st) in [(ctrl, KeyState::Pressed), (v, KeyState::Pressed), (v, KeyState::Released), (ctrl, KeyState::Released)] {
            keyboard.input::<(), _>(self, code, st, smithay::utils::SERIAL_COUNTER.next_serial(), time, |_, _, _| FilterResult::Forward);
        }
    }

    /// Tells the shell about a key it answers. False if no shell is running.
    pub fn shell_action(&self, name: &str) -> bool {
        for s in &self.shell_state.shells {
            s.action(name.to_string());
        }
        !self.shell_state.shells.is_empty()
    }

    /// A click that isn't on the shell closes the shell's menus.
    pub fn tell_shell_about_click(&self, at: smithay::utils::Point<f64, smithay::utils::Logical>) {
        if self.shell_state.shells.is_empty() {
            return;
        }
        use smithay::wayland::seat::WaylandFocus;
        let on_shell = self
            .surface_under(at)
            .and_then(|(t, _)| t.wl_surface().map(|s| s.into_owned()))
            .and_then(|s| self.display_handle.get_client(s.id()).ok())
            .is_some_and(|c| client_is_shell(&c));
        if !on_shell {
            for s in &self.shell_state.shells {
                s.pointer_outside();
            }
        }
    }

    /// The shell started a program: the pointer shows that the computer is
    /// working until a new window appears (launch_done) or a few seconds
    /// pass, as Windows' does; the maintainer found slow starts looked like lost
    /// clicks (roadmap step 15).
    pub fn launching(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        const FOR: std::time::Duration = std::time::Duration::from_secs(7);
        // The pointer's frames: it turns while it shows.
        const FRAME: std::time::Duration = std::time::Duration::from_millis(80);
        self.launching_until = Some(std::time::Instant::now() + FOR);
        self.needs_redraw = true;
        if self.launch_timer {
            return;
        }
        self.launch_timer = self
            .handle
            .insert_source(Timer::from_duration(FRAME), |_, _, data| {
                data.needs_redraw = true;
                if data.launching_until.is_some_and(|t| t > std::time::Instant::now()) {
                    return TimeoutAction::ToDuration(FRAME);
                }
                data.launching_until = None;
                data.launch_timer = false;
                TimeoutAction::Drop
            })
            .is_ok();
    }

    /// A new window appeared: the busy pointer ends.
    pub fn launch_done(&mut self) {
        if self.launching_until.take().is_some() {
            self.needs_redraw = true;
        }
    }

    /// Windows+D: minimises every window; pressed again, brings them back.
    pub fn show_desktop(&mut self) {
        let shown: Vec<WindowElement> = self.window_order.iter().filter(|w| !w.is_minimized() && self.space.element_location(w).is_some()).cloned().collect();
        if shown.is_empty() {
            let back = std::mem::take(&mut self.desktop_shown);
            for w in back {
                self.unminimize(&w);
            }
        } else {
            for w in &shown {
                self.minimize(w);
            }
            self.desktop_shown = shown;
        }
    }

    /// Sends the taskbar what changed in the window list.
    pub fn refresh_window_list(&mut self) {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|f| self.window_order.iter().find(|w| crate::focus::KeyboardFocusTarget::from((*w).clone()) == f).map(WindowElement::id));
        if focused != self.shell_state.focused {
            self.shell_state.focused = focused;
            self.windows_dirty = true;
        }
        if !std::mem::take(&mut self.windows_dirty) {
            return;
        }
        let dh = self.display_handle.clone();
        let windows = self.all_windows();
        let st = &mut self.shell_state;
        // Gone windows.
        st.tracked.retain(|t| {
            let keep = t.window.alive() && windows.contains(&t.window);
            if !keep {
                for (_, h) in &t.handles {
                    h.closed();
                }
            }
            keep
        });
        for w in windows {
            if !st.tracked.iter().any(|t| t.window == w) {
                st.tracked.push(Tracked { window: w.clone(), handles: Vec::new(), sent: None });
            }
        }
        for t in &mut st.tracked {
            let mut fresh = Vec::new();
            for m in &st.managers {
                if t.handles.iter().any(|(id, _)| *id == m.id()) {
                    continue;
                }
                let Ok(client) = dh.get_client(m.id()) else { continue };
                let Ok(h) = client.create_resource::<ZwlrForeignToplevelHandleV1, HandleData, AnvilState<B>>(&dh, m.version(), HandleData { window: t.window.id() }) else { continue };
                m.toplevel(&h);
                fresh.push((m.id(), h));
            }
            let title = t.window.title();
            let app_id = t.window.app_id();
            let mut states = Vec::new();
            if t.window.is_maximized() {
                states.push(zwlr_foreign_toplevel_handle_v1::State::Maximized as u32);
            }
            if t.window.is_minimized() {
                states.push(zwlr_foreign_toplevel_handle_v1::State::Minimized as u32);
            }
            // A minimised window isn't in front, even if the keyboard is
            // still on it (an X11 program that minimised itself).
            if st.focused == Some(t.window.id()) && !t.window.is_minimized() {
                states.push(zwlr_foreign_toplevel_handle_v1::State::Activated as u32);
                // Activated: it has had the attention it asked for.
                t.window.set_attention_flag(false);
            }
            if t.window.wants_attention() {
                states.push(STATE_ATTENTION);
            }
            let now = (title, app_id, states);
            let changed = t.sent.as_ref() != Some(&now);
            for (_, h) in t.handles.iter().chain(fresh.iter()) {
                let is_new = fresh.iter().any(|(_, f)| f == h);
                if !(changed || is_new) {
                    continue;
                }
                h.title(now.0.clone());
                h.app_id(now.1.clone());
                let bytes: Vec<u8> = now.2.iter().flat_map(|s| s.to_ne_bytes()).collect();
                h.state(bytes);
                h.done();
            }
            t.handles.extend(fresh);
            t.sent = Some(now);
        }
    }
}
