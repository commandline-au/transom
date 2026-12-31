//! X11 programs bringing a window of theirs forward (`_NET_ACTIVE_WINDOW`,
//! which Wine sends for SetForegroundWindow and Chromium for its own
//! windows). Smithay's window manager ignores the request, so a second
//! connection to XWayland listens for it: client messages to the root
//! window reach every client that selected SubstructureNotify there.
//!
//! The rule: a program may bring forward its own windows while one of them
//! has the keyboard (Jalousie raising its browser window for a link from an
//! app's window, a Windows program showing its main window again). It can't
//! take the keyboard from another program, the desktop or the secure
//! prompt.

use smithay::reexports::calloop::channel::{channel, Event, Sender};
use smithay::reexports::calloop::LoopHandle;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt, EventMask};
use x11rb::protocol::Event as XEvent;

use crate::focus::KeyboardFocusTarget;
use crate::state::{AnvilState, Backend};

/// Starts listening once XWayland is ready on display `:display`.
pub fn start<B: Backend + 'static>(handle: &LoopHandle<'static, AnvilState<B>>, display: u32) {
    let (tx, rx) = channel::<u32>();
    let inserted = handle.insert_source(rx, |event, _, state| {
        if let Event::Msg(window) = event {
            state.x11_activate_request(window);
        }
    });
    if inserted.is_err() {
        return;
    }
    std::thread::spawn(move || listen(display, tx));
}

fn listen(display: u32, tx: Sender<u32>) {
    let Ok((conn, screen)) = x11rb::connect(Some(&format!(":{display}"))) else {
        tracing::warn!("X11 programs won't be able to bring their windows forward: no second connection to XWayland");
        return;
    };
    let root = conn.setup().roots[screen].root;
    let Some(atom) = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok().and_then(|c| c.reply().ok()).map(|r| r.atom) else { return };
    if conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY)).is_err() || conn.flush().is_err() {
        return;
    }
    while let Ok(event) = conn.wait_for_event() {
        if let XEvent::ClientMessage(m) = event {
            if m.type_ == atom && tx.send(m.window).is_err() {
                return;
            }
        }
    }
}

impl<B: Backend> AnvilState<B> {
    /// An X11 window asked to be brought forward: it is, if the window
    /// with the keyboard is the same program's.
    pub fn x11_activate_request(&mut self, window: u32) {
        let target = self.space.elements().find(|e| e.0.x11_surface().is_some_and(|s| s.window_id() == window)).cloned();
        let Some(target) = target else { return };
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let Some(KeyboardFocusTarget::Window(focused)) = focused else { return };
        let (Some(have), Some(want)) = (focused.x11_surface(), target.0.x11_surface()) else { return };
        if have.window_id() == want.window_id() {
            return;
        }
        let pid = |s: &smithay::xwayland::X11Surface| s.get_client_pid().ok();
        match (pid(have), pid(want)) {
            (Some(a), Some(b)) if a == b => self.focus_window(&target),
            _ => tracing::debug!("an X11 window asked to come forward while another program has the keyboard: refused"),
        }
    }
}
