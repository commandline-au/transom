//! x11-colour COLOUR [WIDTH HEIGHT]: an X11 window filled with one colour,
//! titled "x11-colour". Runs until killed. Prints where each mouse button
//! press arrives (window and screen coordinates) and the window's size when
//! it changes, for the scale tests; and which button went down and up, and
//! where a left-button drag goes (the touchscreen test, R15).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, WindowClass};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

fn main() {
    let ((r, g, b), w, h) = transom_testclients::args().unwrap_or_else(|e| {
        eprintln!("x11-colour: {e}");
        std::process::exit(2)
    });
    let (conn, screen_num) = x11rb::connect(None).unwrap_or_else(|e| {
        eprintln!("x11-colour: cannot connect to the X server: {e}");
        std::process::exit(1)
    });
    let screen = &conn.setup().roots[screen_num];
    let pixel = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    let win = conn.generate_id().expect("id");
    let aux = CreateWindowAux::new().background_pixel(pixel).event_mask(EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON1_MOTION | EventMask::STRUCTURE_NOTIFY);
    conn.create_window(screen.root_depth, win, screen.root, 0, 0, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, screen.root_visual, &aux)
        .expect("create window");
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"x11-colour").expect("title");
    // Its class too: the desktop's log names windows by class, not title.
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"x11-colour\0x11-colour\0").expect("class");
    conn.map_window(win).expect("map");
    conn.flush().expect("flush");
    println!("x11-colour: window shown");
    use std::io::Write;
    loop {
        match conn.wait_for_event() {
            Ok(Event::ButtonPress(e)) => {
                println!("x11-colour: press {} {} root {} {}", e.event_x, e.event_y, e.root_x, e.root_y);
                println!("x11-colour: button {} down", e.detail);
                // Ctrl held (pinch to zoom sends Ctrl and the wheel, R16).
                if u16::from(e.state) & 0x4 != 0 {
                    println!("x11-colour: button {} with ctrl", e.detail);
                }
            }
            Ok(Event::ButtonRelease(e)) => println!("x11-colour: button {} up at {} {}", e.detail, e.event_x, e.event_y),
            Ok(Event::MotionNotify(e)) => println!("x11-colour: drag {} {}", e.event_x, e.event_y),
            Ok(Event::ConfigureNotify(e)) => println!("x11-colour: size {}x{} at {},{}", e.width, e.height, e.x, e.y),
            Ok(_) => {}
            Err(_) => break,
        }
        let _ = std::io::stdout().flush();
    }
}
