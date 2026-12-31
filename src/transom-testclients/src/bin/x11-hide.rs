//! x11-hide: an X11 window that closes to the tray and comes back, as
//! Steam's does (R13: the taskbar button goes with it): SIGUSR1 withdraws it
//! (unmaps, not minimised), SIGUSR2 shows it again. Prints its state.
//!   x11-hide TITLE

use std::sync::atomic::{AtomicU8, Ordering};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, WindowClass};
use x11rb::wrapper::ConnectionExt as _;

static WANT: AtomicU8 = AtomicU8::new(0);

extern "C" fn on_signal(sig: libc::c_int) {
    WANT.store(if sig == libc::SIGUSR1 { 1 } else { 2 }, Ordering::SeqCst);
}

fn main() {
    let title = std::env::args().nth(1).unwrap_or_else(|| "x11-hide".into());
    unsafe {
        libc::signal(libc::SIGUSR1, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR2, on_signal as *const () as libc::sighandler_t);
    }
    let (conn, screen) = x11rb::connect(None).expect("X display");
    let s = &conn.setup().roots[screen];
    let win = conn.generate_id().unwrap();
    conn.create_window(s.root_depth, win, s.root, 100, 100, 400, 300, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().background_pixel(0x00336699).event_mask(EventMask::STRUCTURE_NOTIFY)).unwrap();
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes()).unwrap();
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"x11-hide\0X11-hide\0").unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    println!("X11-HIDE-SHOWN");
    loop {
        match WANT.swap(0, Ordering::SeqCst) {
            1 => {
                conn.unmap_window(win).unwrap();
                conn.flush().unwrap();
                println!("X11-HIDE-HIDDEN");
            }
            2 => {
                conn.map_window(win).unwrap();
                conn.flush().unwrap();
                println!("X11-HIDE-SHOWN");
            }
            _ => {}
        }
        while let Ok(Some(_)) = conn.poll_for_event() {}
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
