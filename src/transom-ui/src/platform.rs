//! The Slint platform: one calloop event loop for Wayland, Slint's timers,
//! the desktop settings watch and whatever sources the program adds (a
//! terminal's pty, the shell's D-Bus connection).

use crate::window::{self, WaylandWindow};
use crate::wl::{self, Globals, Wl, GLOBALS};
use slint::platform::{Clipboard, EventLoopProxy, Platform, WindowAdapter};
use slint::{EventLoopError, PlatformError};
use smithay_client_toolkit::reexports::calloop::channel::{self, Channel, Sender};
use smithay_client_toolkit::reexports::calloop::generic::Generic;
use smithay_client_toolkit::reexports::calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::{registry_queue_init, GlobalList};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::compositor::CompositorState;
use smithay_client_toolkit::shell::wlr_layer::LayerShell;
use smithay_client_toolkit::shell::xdg::XdgShell;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Callback = Box<dyn FnOnce() + Send>;

#[derive(Clone)]
struct Proxy {
    signal: Arc<Mutex<Option<LoopSignal>>>,
    quit: Arc<AtomicBool>,
    sender: Arc<Mutex<Sender<Callback>>>,
}

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), EventLoopError> {
        self.quit.store(true, Ordering::Release);
        if let Some(s) = self.signal.lock().unwrap().as_ref() {
            s.wakeup();
        }
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Callback) -> Result<(), EventLoopError> {
        self.sender.lock().unwrap().send(event).map_err(|_| EventLoopError::EventLoopTerminated)
    }
}

struct TransomPlatform {
    proxy: Proxy,
    event_loop: RefCell<Option<EventLoop<'static, Wl>>>,
    wl: RefCell<Option<Wl>>,
    channel: RefCell<Option<Channel<Callback>>>,
    context: OnceCell<i_slint_core::SlintContextWeak>,
}

thread_local! {
    static HANDLE: RefCell<Option<LoopHandle<'static, Wl>>> = const { RefCell::new(None) };
}

/// Connects to the compositor and makes Slint draw through it. `app_id`
/// names the program to the compositor and taskbar (its desktop file name,
/// such as `transom-notepad`).
pub fn init(app_id: &str) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("can't reach the desktop (Wayland): {e}"))?;
    let (list, queue) = registry_queue_init::<Wl>(&conn).map_err(|e| format!("Wayland registry: {e}"))?;
    let qh: QueueHandle<Wl> = queue.handle();
    let event_loop: EventLoop<'static, Wl> = EventLoop::try_new().map_err(|e| format!("event loop: {e}"))?;
    WaylandSource::new(conn.clone(), queue).insert(event_loop.handle()).map_err(|e| format!("event loop: {e}"))?;
    let compositor = CompositorState::bind(&list, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
    let xdg = XdgShell::bind(&list, &qh).ok();
    let layer = LayerShell::bind(&list, &qh).ok();
    let wl = Wl::new(&list, &qh, event_loop.handle())?;
    // Both are needed to draw sharply at a scale such as 125%: the first says
    // what scale the screen has, the second shows the larger picture at the
    // window's size.
    let fractional = list.bind(&qh, 1..=1, ()).ok();
    let viewporter = list.bind(&qh, 1..=1, ()).ok();
    let (fractional, viewporter) = match (fractional, viewporter) {
        (Some(f), Some(v)) => (Some(f), Some(v)),
        _ => (None, None),
    };
    GLOBALS.with(|g| *g.borrow_mut() = Some(Rc::new(Globals { conn, qh, list, compositor, xdg, layer, fractional, viewporter, app_id: app_id.to_string() })));
    HANDLE.with(|h| *h.borrow_mut() = Some(event_loop.handle()));

    // The user's light/dark choice, followed while running.
    if let Some(fd) = crate::settings::watch() {
        let _ = event_loop.handle().insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, fd, _| {
            crate::settings::drain(fd.as_fd());
            crate::settings::reload();
            Ok(PostAction::Continue)
        });
    }

    let (sender, channel) = channel::channel();
    let platform = TransomPlatform {
        proxy: Proxy { signal: Arc::new(Mutex::new(Some(event_loop.get_signal()))), quit: Arc::new(AtomicBool::new(false)), sender: Arc::new(Mutex::new(sender)) },
        event_loop: RefCell::new(Some(event_loop)),
        wl: RefCell::new(Some(wl)),
        channel: RefCell::new(Some(channel)),
        context: OnceCell::new(),
    };
    slint::platform::set_platform(Box::new(platform)).map_err(|e| format!("Slint: {e}"))?;
    crate::settings::apply(&crate::settings::desktop());
    Ok(())
}

/// The event loop, for adding the program's own sources.
pub fn loop_handle() -> LoopHandle<'static, Wl> {
    HANDLE.with(|h| h.borrow().clone()).expect("transom_ui::init() was not called")
}

/// Gives the connection, its globals and queue to code that binds more
/// Wayland protocols (the shell binds the window list).
pub fn with_wayland<R>(f: impl FnOnce(&Connection, &GlobalList, &QueueHandle<Wl>) -> R) -> R {
    let g = wl::globals();
    f(&g.conn, &g.list, &g.qh)
}

/// Ends the event loop (and so usually the program).
pub fn quit() {
    let _ = slint::quit_event_loop();
}

/// Starts a program on its own, detached from this one: it gets its own
/// session, so closing this program doesn't close it, and its own cgroup in
/// the person's session (`app-NAME`, transom_config::session), so Task
/// Manager and `transom ps` name it and it can have limits of its own.
pub fn spawn(program: &str, args: &[&str]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.args(args).stdin(std::process::Stdio::null());
    // X11 programs need the session's DISPLAY, which the compositor writes
    // once XWayland is ready; a program started before that (the desktop
    // shell is one) doesn't have it in its own environment.
    if std::env::var_os("DISPLAY").is_none() {
        for (k, v) in session_env() {
            c.env(k, v);
        }
    }
    // A Flatpak app (`flatpak run [options] ID ...`) is named by its ID.
    let named = match program.rsplit('/').next() {
        Some("flatpak") => args.iter().skip_while(|a| **a != "run").skip(1).find(|a| !a.starts_with('-')).copied().unwrap_or(program),
        _ => program,
    };
    let procs = transom_config::session::program_dir(&transom_config::session::app_name(named))
        .and_then(|d| std::ffi::CString::new(d.join("cgroup.procs").into_os_string().into_encoded_bytes()).ok());
    unsafe {
        c.pre_exec(move || {
            libc::setsid();
            // (Only system calls here, between fork and exec.)
            if let Some(p) = &procs {
                let fd = libc::open(p.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                if fd >= 0 {
                    libc::write(fd, b"0".as_ptr().cast(), 1);
                    libc::close(fd);
                }
            }
            Ok(())
        });
    }
    let mut child = c.spawn()?;
    // Reaped in the background so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// What `$XDG_RUNTIME_DIR/transom-session.env` exports (the compositor's
/// `write_session_env`: WAYLAND_DISPLAY, and DISPLAY once XWayland is up).
pub fn session_env() -> Vec<(String, String)> {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return Vec::new() };
    let text = std::fs::read_to_string(std::path::Path::new(&dir).join("transom-session.env")).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.strip_prefix("export "))
        .filter_map(|l| l.split_once('='))
        .filter(|(k, v)| matches!(*k, "DISPLAY" | "WAYLAND_DISPLAY") && !v.is_empty())
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

impl Platform for TransomPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(WaylandWindow::new())
    }

    fn bind_context(&self, ctx: i_slint_core::SlintContextWeak, _: i_slint_core::InternalToken) {
        let _ = self.context.set(ctx);
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let mut event_loop = self.event_loop.borrow_mut().take().ok_or_else(|| PlatformError::Other("the event loop is already running".into()))?;
        let mut wl = self.wl.borrow_mut().take().expect("Wayland state");
        let queued: Rc<RefCell<Vec<Callback>>> = Rc::default();
        let token = self.channel.borrow_mut().take().and_then(|ch| {
            let q = queued.clone();
            event_loop
                .handle()
                .insert_source(ch, move |ev, _, _| {
                    if let channel::Event::Msg(cb) = ev {
                        q.borrow_mut().push(cb);
                    }
                })
                .ok()
        });
        self.proxy.quit.store(false, Ordering::Release);
        let g = wl::globals();
        let mut result = Ok(());
        while !self.proxy.quit.load(Ordering::Acquire) {
            slint::platform::update_timers_and_animations();
            for cb in queued.take() {
                cb();
            }
            wl.sync(&g.qh);
            for w in window::all() {
                w.render(&mut wl);
            }
            let _ = g.conn.flush();
            let timeout = slint::platform::duration_until_next_timer_update();
            if let Err(e) = event_loop.dispatch(timeout, &mut wl) {
                result = Err(PlatformError::Other(format!("event loop: {e}")));
                break;
            }
        }
        // Kept for a later run_event_loop() (Slint allows several).
        if let Some(t) = token {
            event_loop.handle().remove(t);
        }
        let (sender, ch) = channel::channel();
        *self.proxy.sender.lock().unwrap() = sender;
        *self.channel.borrow_mut() = Some(ch);
        *self.event_loop.borrow_mut() = Some(event_loop);
        *self.wl.borrow_mut() = Some(wl);
        result
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(self.proxy.clone()))
    }

    fn set_clipboard_text(&self, text: &str, clipboard: Clipboard) {
        if clipboard == Clipboard::DefaultClipboard {
            wl::CLIPBOARD_OUT.with(|c| *c.borrow_mut() = Some(text.to_string()));
            if let Some(s) = self.proxy.signal.lock().unwrap().as_ref() {
                s.wakeup();
            }
        }
    }

    fn clipboard_text(&self, clipboard: Clipboard) -> Option<String> {
        if clipboard == Clipboard::DefaultClipboard { wl::CLIPBOARD_IN.with(|c| c.borrow().clone()) } else { None }
    }
}

use std::os::fd::AsFd;
