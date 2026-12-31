//! x11-cursor [hide|later]: a green X11 window, 640 by 480, whose cursor is
//! its own 32-bit colour one (solid red, 32 pixels, its hot spot at the top
//! left), made with RENDER as libXcursor makes them (Wine's colour cursors
//! too); `hide` gives it an empty cursor instead. For tests/vm/win-cursor.ini
//! (R14): whether Xwayland and the compositor show a program's own cursor
//! without Wine in between. `later` starts with a blue cursor and gives the
//! window the red one 8 seconds after it shows, the pointer still on it
//! (R14 patch 5, C&C Remastered: Xwayland sends a new cursor picture only
//! once the compositor says the last was drawn; from no cursor to one it
//! does not wait). Runs until killed.

use x11rb::connection::Connection;
use x11rb::protocol::render::{self, ConnectionExt as _, PictType};
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt, CreateGCAux, CreateWindowAux, ImageFormat, PropMode, WindowClass};
use x11rb::wrapper::ConnectionExt as _;

fn main() {
    let hide = std::env::args().nth(1).as_deref() == Some("hide");
    let later = std::env::args().nth(1).as_deref() == Some("later");
    let (conn, screen_num) = x11rb::connect(None).unwrap_or_else(|e| {
        eprintln!("x11-cursor: cannot connect to the X server: {e}");
        std::process::exit(1)
    });
    let screen = &conn.setup().roots[screen_num];
    let win = conn.generate_id().expect("id");
    let aux = CreateWindowAux::new().background_pixel(0x20c040);
    conn.create_window(screen.root_depth, win, screen.root, 0, 0, 640, 480, 0, WindowClass::INPUT_OUTPUT, screen.root_visual, &aux).expect("create window");
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"x11-cursor").expect("title");

    // The ARGB32 picture format; a cursor of a depth-32 pixmap of it, one
    // colour throughout.
    let formats = conn.render_query_pict_formats().expect("render").reply().expect("formats");
    let argb = formats
        .formats
        .iter()
        .find(|f| f.type_ == PictType::DIRECT && f.depth == 32 && f.direct.alpha_mask == 0xff && f.direct.red_shift == 16 && f.direct.alpha_shift == 24)
        .expect("an ARGB32 format")
        .id;
    let make = |size: u16, pixel: u32| {
        let pixmap = conn.generate_id().expect("id");
        conn.create_pixmap(32, pixmap, win, size, size).expect("pixmap");
        let gc = conn.generate_id().expect("id");
        conn.create_gc(gc, pixmap, &CreateGCAux::new()).expect("gc");
        let data: Vec<u8> = std::iter::repeat(pixel.to_le_bytes()).take(size as usize * size as usize).flatten().collect();
        conn.put_image(ImageFormat::Z_PIXMAP, pixmap, gc, size, size, 0, 0, 0, 32, &data).expect("image");
        let picture = conn.generate_id().expect("id");
        conn.render_create_picture(picture, pixmap, argb, &render::CreatePictureAux::new()).expect("picture");
        let cursor = conn.generate_id().expect("id");
        conn.render_create_cursor(cursor, picture, 0, 0).expect("cursor");
        cursor
    };
    let cursor = if hide { make(1, 0) } else if later { make(32, 0xff0000ff) } else { make(32, 0xffff0000) };
    conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(cursor)).expect("set cursor");
    conn.map_window(win).expect("map");
    conn.flush().expect("flush");
    println!("x11-cursor: window shown");
    if later {
        std::thread::sleep(std::time::Duration::from_secs(8));
        let red = make(32, 0xffff0000);
        conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(red)).expect("set cursor");
        conn.flush().expect("flush");
        println!("x11-cursor: cursor changed");
    }
    loop {
        if conn.wait_for_event().is_err() {
            break;
        }
    }
}
