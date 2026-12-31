//! x11-warp: an X11 game's window as Euro Truck Simulator 2's (R14,
//! tests/vm/x11-warp.ini): shown, then full screen (_NET_WM_STATE), then
//! resizing itself as ETS2 did at its start (the screen's height less 60,
//! then the whole screen again); its own pointer (the X cursor hidden); at
//! each press it warps the pointer to where the press was, as games keep
//! their pointer in step (XWayland turns that into a pointer lock with a
//! position hint). Prints each press and the pointer's last position:
//! "x11-warp: press X Y" and "x11-warp: motion X Y". Runs until killed.
//!
//! `x11-warp elsewhere` starts as ETS2 did on the M4700 (R14 patch 3): a
//! 1x1 window, away from the pointer, that grabs the pointer (owner events,
//! its empty cursor) and warps it (on the root window) to itself before
//! going full screen.
//! The pointer still over another X11 window, XWayland locks that window
//! (its lock never becomes active), yet moves its own pointer by the
//! relative motion from then on.
//!
//! `x11-warp centre` starts the same, then plays as ETS2 does (R14 patch 5,
//! M4700): after each move it puts the pointer back in the middle of the
//! screen and moves its own (drawn) pointer by how far it went from there.
//! At a press it prints "x11-warp: centre-press X Y moved DX DY" (where the
//! press was, how far its own pointer moved since the last press) and
//! CLICK-AT-CENTRE, or
//! CLICK-JUMPED when the press came from somewhere else (the compositor put
//! XWayland's pointer where its own was: the game took it for a move).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, GrabMode, PropMode, WindowClass};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use std::io::Write;

fn main() {
    let (conn, screen_num) = x11rb::connect(None).unwrap_or_else(|e| {
        eprintln!("x11-warp: cannot connect to the X server: {e}");
        std::process::exit(1)
    });
    let screen = &conn.setup().roots[screen_num];
    let (sw, sh) = (screen.width_in_pixels, screen.height_in_pixels);
    let root = screen.root;
    let centre = std::env::args().nth(1).as_deref() == Some("centre");
    let elsewhere = centre || std::env::args().nth(1).as_deref() == Some("elsewhere");
    let win = conn.generate_id().expect("id");
    let aux = CreateWindowAux::new().background_pixel(0x2060e0).event_mask(EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION | EventMask::STRUCTURE_NOTIFY);
    let (w0, h0) = if elsewhere { (1, 1) } else { (800, 600) };
    conn.create_window(screen.root_depth, win, root, 0, 0, w0, h0, 0, WindowClass::INPUT_OUTPUT, screen.root_visual, &aux).expect("create window");
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"x11-warp").expect("title");
    // Its class too: the desktop's log names windows by class, not title.
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"x11-warp\0x11-warp\0").expect("class");
    // An empty cursor: the game draws its own.
    let pix = conn.generate_id().expect("id");
    conn.create_pixmap(1, pix, win, 1, 1).expect("pixmap");
    let cursor = conn.generate_id().expect("id");
    conn.create_cursor(cursor, pix, pix, 0, 0, 0, 0, 0, 0, 0, 0).expect("cursor");
    conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(cursor)).expect("set cursor");
    conn.map_window(win).expect("map");
    conn.flush().expect("flush");
    if elsewhere {
        std::thread::sleep(std::time::Duration::from_millis(800));
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let grab = conn
            .grab_pointer(true, win, mask, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, cursor, x11rb::CURRENT_TIME)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.status);
        println!("x11-warp: grab {grab:?}");
        conn.flush().expect("flush");
        // (Once XWayland has hidden the cursor, as ETS2's log showed:
        // XWayland emulates a warp only with no cursor shown. Games warp
        // every frame; twice is enough.)
        // Warped on the root window, to where its window is (ETS2's lock
        // was on Steam's window, the one under the pointer: XWayland
        // emulates a warp on the root in the pointer's window; one on its
        // own window while the pointer is elsewhere it drops).
        let at = conn.translate_coordinates(win, root, 0, 0).ok().and_then(|c| c.reply().ok()).map_or((0, 0), |r| (r.dst_x, r.dst_y));
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let _ = conn.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, at.0, at.1);
            conn.flush().expect("flush");
        }
    }
    let atom = |n: &[u8]| conn.intern_atom(false, n).expect("atom").reply().expect("atom").atom;
    let (state, full) = (atom(b"_NET_WM_STATE"), atom(b"_NET_WM_STATE_FULLSCREEN"));
    std::thread::sleep(std::time::Duration::from_millis(800));
    let ev = ClientMessageEvent::new(32, win, state, [1, full, 0, 1, 0]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev).expect("fullscreen");
    conn.flush().expect("flush");
    std::thread::sleep(std::time::Duration::from_millis(800));
    conn.configure_window(win, &ConfigureWindowAux::new().width(u32::from(sw)).height(u32::from(sh) - 60)).expect("resize");
    conn.flush().expect("flush");
    std::thread::sleep(std::time::Duration::from_millis(300));
    conn.configure_window(win, &ConfigureWindowAux::new().width(u32::from(sw)).height(u32::from(sh))).expect("resize");
    conn.flush().expect("flush");
    println!("x11-warp: window shown");
    let _ = std::io::stdout().flush();
    let (cx, cy) = ((sw / 2) as i16, (sh / 2) as i16);
    let (mut moved_x, mut moved_y) = (0i32, 0i32);
    if centre {
        // (Its start: the pointer in the middle, before any move counts.)
        let _ = conn.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, cx, cy);
        let _ = conn.flush();
    }
    loop {
        match conn.wait_for_event() {
            Ok(Event::MotionNotify(e)) if centre => {
                if (e.root_x, e.root_y) != (cx, cy) {
                    moved_x += i32::from(e.root_x - cx);
                    moved_y += i32::from(e.root_y - cy);
                    println!("x11-warp: centre-move to {} {}", e.root_x, e.root_y);
                    let _ = conn.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, cx, cy);
                    let _ = conn.flush();
                }
            }
            Ok(Event::ButtonPress(e)) if centre => {
                let at = (e.root_x - cx).abs() <= 4 && (e.root_y - cy).abs() <= 4;
                println!("x11-warp: centre-press {} {} moved {moved_x} {moved_y} {}", e.root_x, e.root_y, if at { "CLICK-AT-CENTRE" } else { "CLICK-JUMPED" });
                (moved_x, moved_y) = (0, 0);
            }
            Ok(Event::ButtonPress(e)) => {
                println!("x11-warp: press {} {}", e.event_x, e.event_y);
                let _ = conn.warp_pointer(x11rb::NONE, win, 0, 0, 0, 0, e.event_x, e.event_y);
                let _ = conn.flush();
            }
            Ok(Event::MotionNotify(e)) => println!("x11-warp: motion {} {}", e.event_x, e.event_y),
            Ok(Event::ConfigureNotify(e)) => println!("x11-warp: size {}x{} at {},{}", e.width, e.height, e.x, e.y),
            Ok(_) => {}
            Err(_) => break,
        }
        let _ = std::io::stdout().flush();
    }
}
