//! The shell's side of the compositor's protocols: the window list
//! (wlr-foreign-toplevel-management) and transom_shell_v1.

use std::cell::RefCell;
use std::sync::Arc;

use transom_protocols::client::capture::transom_sharing_v1::{self, TransomSharingV1};
use transom_protocols::client::transom_shell_v1::{self, TransomShellV1};
use transom_ui::reexports::client::{backend::ObjectData, Connection, Proxy, QueueHandle};
use transom_ui::reexports::sctk::dispatch2::Dispatch2;
use transom_ui::Wl;
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    pub title: String,
    pub app_id: String,
    pub active: bool,
    pub minimized: bool,
    pub maximized: bool,
    /// Full screen (R16: the desktop's widgets aren't seen behind it).
    pub fullscreen: bool,
    /// It wants attention (its button is highlighted until it's activated).
    pub attention: bool,
}

/// The compositor's own state value for a window that wants attention
/// (transom-compositor foreign.rs, STATE_ATTENTION).
const STATE_ATTENTION: u32 = 0x5452_0001;

#[derive(Debug, Clone)]
pub struct Win {
    pub handle: ZwlrForeignToplevelHandleV1,
    pub info: Info,
    pending: Info,
    /// Shown once the compositor has described it fully.
    pub ready: bool,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
    static SHELL: RefCell<Option<TransomShellV1>> = const { RefCell::new(None) };
    static SHARING: RefCell<Option<TransomSharingV1>> = const { RefCell::new(None) };
}

/// The open windows, in the order they opened.
pub fn windows() -> Vec<Win> {
    WINDOWS.with(|w| w.borrow().iter().filter(|w| w.ready).cloned().collect())
}

pub struct ManagerData;
pub struct HandleData;
pub struct ShellData;
pub struct SharingData;

/// Binds both protocols. False if the compositor didn't offer them (the
/// shell isn't Transom's, or this program isn't the shell).
pub fn bind() -> bool {
    transom_ui::with_wayland(|_, globals, qh| {
        let m = globals.bind::<ZwlrForeignToplevelManagerV1, Wl, ManagerData>(qh, 1..=3, ManagerData).is_ok();
        let s = globals.bind::<TransomShellV1, Wl, ShellData>(qh, 1..=1, ShellData).ok();
        let has_shell = s.is_some();
        SHELL.with(|x| *x.borrow_mut() = s);
        // Screen sharing (docs/screen-sharing.md); a compositor without it
        // simply has nothing to show.
        let sh = globals.bind::<TransomSharingV1, Wl, SharingData>(qh, 1..=1, SharingData).ok();
        SHARING.with(|x| *x.borrow_mut() = sh);
        m && has_shell
    })
}

pub fn sign_out() {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.sign_out();
        }
    });
}

/// A program was started: the compositor shows the busy pointer until its
/// window appears.
pub fn launching() {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.launching();
        }
    });
}

thread_local! {
    /// A longer busy pointer (launching_for): its timer, kept alive.
    static LONG_LAUNCH: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// The busy pointer for up to `seconds` (the compositor shows it for a few
/// seconds each time it is asked): asked again every 5 s until a new window
/// appears or the time is up.
pub fn launching_for(seconds: u32) {
    launching();
    if seconds <= 7 {
        return;
    }
    let before = WINDOWS.with(|w| w.borrow().len());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(seconds as u64);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(5), move || {
        let now = WINDOWS.with(|w| w.borrow().len());
        if now > before || std::time::Instant::now() >= until {
            LONG_LAUNCH.with(|l| *l.borrow_mut() = None);
            return;
        }
        launching();
    });
    LONG_LAUNCH.with(|l| *l.borrow_mut() = Some(t));
}

/// From another of the desktop's programs (File Explorer, R13): asks the
/// shell, over the session bus, for the busy pointer.
pub fn launching_elsewhere(seconds: u32) {
    // Waited for (up to a second): transom-open exits straight after, which
    // ended the call before it was sent (R13; File Explorer, which stays
    // running, wasn't affected), and the caller never hangs on the shell.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok(conn) = zbus::blocking::Connection::session() {
            let _ = conn.call_method(Some("org.transom.Shell"), "/org/transom/Shell", Some("org.transom.Shell1"), "Launching", &(seconds,));
        }
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
}

/// The taskbar's Stop: ends a share in the compositor.
pub fn stop_sharing(id: u32) {
    SHARING.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.stop(id);
        }
    });
}

pub fn lock() {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.lock();
        }
    });
}

/// Ctrl+V for the window with the keyboard, once the shell's panel has
/// closed (R15: clipboard history and the emoji panel).
pub fn paste() {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.paste();
        }
    });
}

/// The start menu's Snipping Tool (R13): the snip bar, as Windows+Shift+S.
pub fn snip() {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.snip();
        }
    });
}

/// An alarm ringing (R16): shown on the lock screen too; "" when it stops.
pub fn alarm(text: &str, snooze: bool) {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.alarm(text.to_string(), snooze as u32);
        }
    });
}

pub fn show_desktop() {
    SHELL.with(|s| {
        if let Some(s) = s.borrow().as_ref() {
            s.show_desktop();
        }
    });
}

impl Dispatch2<ZwlrForeignToplevelManagerV1, Wl> for ManagerData {
    fn event(&self, _: &mut Wl, _: &ZwlrForeignToplevelManagerV1, event: manager::Event, _: &Connection, _: &QueueHandle<Wl>) {
        if let manager::Event::Toplevel { toplevel } = event {
            WINDOWS.with(|w| w.borrow_mut().push(Win { handle: toplevel, info: Info::default(), pending: Info::default(), ready: false }));
        }
    }

    fn event_created_child(_opcode: u16, qh: &QueueHandle<Wl>) -> Arc<dyn ObjectData> {
        qh.make_data::<ZwlrForeignToplevelHandleV1, HandleData>(HandleData)
    }
}

impl Dispatch2<ZwlrForeignToplevelHandleV1, Wl> for HandleData {
    fn event(&self, _: &mut Wl, h: &ZwlrForeignToplevelHandleV1, event: handle::Event, _: &Connection, _: &QueueHandle<Wl>) {
        let changed = WINDOWS.with(|w| {
            let mut ws = w.borrow_mut();
            let Some(i) = ws.iter().position(|x| x.handle.id() == h.id()) else { return false };
            let win = &mut ws[i];
            match event {
                handle::Event::Title { title } => win.pending.title = title,
                handle::Event::AppId { app_id } => win.pending.app_id = app_id,
                handle::Event::State { state } => {
                    let states: Vec<u32> = state.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
                    win.pending.active = states.contains(&(handle::State::Activated as u32));
                    win.pending.minimized = states.contains(&(handle::State::Minimized as u32));
                    win.pending.maximized = states.contains(&(handle::State::Maximized as u32));
                    win.pending.fullscreen = states.contains(&(handle::State::Fullscreen as u32));
                    win.pending.attention = states.contains(&STATE_ATTENTION);
                }
                handle::Event::Done => {
                    let changed = !win.ready || win.info != win.pending;
                    win.info = win.pending.clone();
                    win.ready = true;
                    return changed;
                }
                handle::Event::Closed => {
                    ws[i].handle.destroy();
                    ws.remove(i);
                    return true;
                }
                _ => {}
            }
            false
        });
        if changed {
            super::windows_changed();
        }
    }
}

impl Dispatch2<TransomShellV1, Wl> for ShellData {
    fn event(&self, _: &mut Wl, _: &TransomShellV1, event: transom_shell_v1::Event, _: &Connection, _: &QueueHandle<Wl>) {
        match event {
            transom_shell_v1::Event::Action { name } => super::action(&name),
            transom_shell_v1::Event::PointerOutside => super::close_flyouts(),
            transom_shell_v1::Event::AlarmAnswer { answer } => super::alarms::answer(&answer),
            _ => {}
        }
    }
}

impl Dispatch2<TransomSharingV1, Wl> for SharingData {
    fn event(&self, _: &mut Wl, _: &TransomSharingV1, event: transom_sharing_v1::Event, _: &Connection, _: &QueueHandle<Wl>) {
        match event {
            transom_sharing_v1::Event::Started { id, app, what } => super::sharing_started(id, app, what),
            transom_sharing_v1::Event::Stopped { id } => super::sharing_stopped(id),
            _ => {}
        }
    }
}
