//! x11-info: the X11 windows shown and which has the keyboard, for VM tests
//! that need to know how a program made its windows (managed or
//! override-redirect, full-screen, its title). Also its window type, class,
//! the window it belongs to (WM_TRANSIENT_FOR) and process, for looking at
//! what a game made on real hardware (R14). `x11-info all` lists unmapped
//! windows too, with every property's name and size; `x11-info cursor`
//! where the pointer is and the cursor image the X server shows there;
//! `x11-info track [seconds]` where the X pointer goes (its jumps, and its
//! place at each button change).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, MapState};

fn main() {
    let (conn, screen) = match x11rb::connect(None) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("x11-info: {e}");
            std::process::exit(1);
        }
    };
    let root = conn.setup().roots[screen].root;
    let all = std::env::args().nth(1).as_deref() == Some("all");
    // `x11-info track [seconds]`: where the X pointer goes, polled every
    // 4 ms (a game's own grab keeps its events from other clients): its
    // place every quarter second, every jump of more than 20 pixels between
    // two polls (a warp, or the pointer put back), and every button change
    // with the place just before it (R14, ETS2's clicks off its cursor).
    if std::env::args().nth(1).as_deref() == Some("track") {
        let secs: u64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(30);
        let start = std::time::Instant::now();
        let mut last: Option<(i16, i16, u16)> = None;
        let mut shown = std::time::Instant::now() - std::time::Duration::from_secs(1);
        while start.elapsed().as_secs() < secs {
            if let Some(p) = conn.query_pointer(root).ok().and_then(|c| c.reply().ok()) {
                let (x, y, b) = (p.root_x, p.root_y, u16::from(p.mask) & 0x1f00);
                let t = start.elapsed().as_millis();
                if let Some((lx, ly, lb)) = last {
                    if b != lb {
                        println!("{t:6} buttons {lb:#06x} -> {b:#06x} at {x},{y} (just before {lx},{ly})");
                    } else if (x - lx).abs() > 20 || (y - ly).abs() > 20 {
                        println!("{t:6} jump {lx},{ly} -> {x},{y}");
                    } else if shown.elapsed().as_millis() >= 250 && (x, y) != (lx, ly) {
                        println!("{t:6} at {x},{y}");
                        shown = std::time::Instant::now();
                    }
                } else {
                    println!("{t:6} start {x},{y} child 0x{:x}", p.child);
                }
                last = Some((x, y, b));
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("cursor") {
        use x11rb::protocol::xfixes::ConnectionExt as _;
        let _ = conn.xfixes_query_version(5, 0).ok().and_then(|c| c.reply().ok());
        if let Some(p) = conn.query_pointer(root).ok().and_then(|c| c.reply().ok()) {
            println!("pointer {},{} child 0x{:x}", p.root_x, p.root_y, p.child);
        }
        match conn.xfixes_get_cursor_image().ok().and_then(|c| c.reply().ok()) {
            Some(c) => {
                let visible = c.cursor_image.iter().filter(|p| *p >> 24 != 0).count();
                println!("cursor {}x{} hot {},{} serial {} visible-pixels {}", c.width, c.height, c.xhot, c.yhot, c.cursor_serial, visible);
            }
            None => println!("cursor image unavailable"),
        }
        return;
    }
    let atom = |n: &str| conn.intern_atom(false, n.as_bytes()).ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
    let (net_name, utf8, state) = (atom("_NET_WM_NAME"), atom("UTF8_STRING"), atom("_NET_WM_STATE"));
    let (wtype, pid) = (atom("_NET_WM_WINDOW_TYPE"), atom("_NET_WM_PID"));
    let atom_name = |a: u32| conn.get_atom_name(a).ok().and_then(|c| c.reply().ok()).map(|r| String::from_utf8_lossy(&r.name).into_owned()).unwrap_or_default();
    let cards = |w: u32, prop: u32, ty: AtomEnum| -> Vec<u32> { conn.get_property(false, w, prop, ty, 0, 32).ok().and_then(|c| c.reply().ok()).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default() };
    let focus = conn.get_input_focus().ok().and_then(|c| c.reply().ok()).map(|r| r.focus).unwrap_or(0);
    println!("focus 0x{focus:x}");
    let Ok(Ok(tree)) = conn.query_tree(root).map(|c| c.reply()) else { return };
    // The window manager reparents managed windows into frames of its own:
    // a frame's program window is its child.
    for frame in tree.children {
        let Ok(Ok(fattr)) = conn.get_window_attributes(frame).map(|c| c.reply()) else { continue };
        let inner = conn.query_tree(frame).ok().and_then(|c| c.reply().ok()).map(|t| t.children).unwrap_or_default();
        let w = if inner.len() == 1 { inner[0] } else { frame };
        let Ok(Ok(mut attr)) = conn.get_window_attributes(w).map(|c| c.reply()) else { continue };
        if all {
            println!("class 0x{w:x} {:?}", attr.class);
        }
        if w != frame {
            println!("frame 0x{frame:x} map={:?}", fattr.map_state);
            if fattr.map_state != MapState::VIEWABLE {
                attr.map_state = fattr.map_state;
            }
        }
        if attr.map_state != MapState::VIEWABLE && !all {
            continue;
        }
        let geo = conn.get_geometry(frame).ok().and_then(|c| c.reply().ok());
        let name = conn
            .get_property(false, w, net_name, utf8, 0, 256)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).into_owned())
            .filter(|s| !s.is_empty())
            .or_else(|| conn.get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256).ok().and_then(|c| c.reply().ok()).map(|r| String::from_utf8_lossy(&r.value).into_owned()))
            .unwrap_or_default();
        let states: Vec<String> = conn
            .get_property(false, w, state, AtomEnum::ATOM, 0, 32)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(|v| v.collect::<Vec<u32>>()))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|a| conn.get_atom_name(a).ok().and_then(|c| c.reply().ok()).map(|r| String::from_utf8_lossy(&r.name).into_owned()))
            .collect();
        let (x, y, wd, ht) = geo.map(|g| (g.x, g.y, g.width, g.height)).unwrap_or_default();
        let types: Vec<String> = cards(w, wtype, AtomEnum::ATOM).into_iter().map(|a| atom_name(a).trim_start_matches("_NET_WM_WINDOW_TYPE_").to_string()).collect();
        let class = conn
            .get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).replace('\0', " ").trim().to_string())
            .unwrap_or_default();
        let owner = cards(w, AtomEnum::WM_TRANSIENT_FOR.into(), AtomEnum::WINDOW).first().map(|o| format!(" for=0x{o:x}")).unwrap_or_default();
        let pid = cards(w, pid, AtomEnum::CARDINAL).first().map(|p| format!(" pid={p}")).unwrap_or_default();
        println!(
            "window 0x{w:x} {}x{}+{}+{} {} name={name:?} state={} type={} class={class:?}{owner}{pid}",
            wd,
            ht,
            x,
            y,
            if attr.override_redirect { "override-redirect" } else { "managed" },
            states.join(","),
            types.join(",")
        );
        if all {
            println!("  map={:?}", attr.map_state);
            let props = conn.list_properties(w).ok().and_then(|c| c.reply().ok()).map(|r| r.atoms).unwrap_or_default();
            for a in props {
                let Some(r) = conn.get_property(false, w, a, AtomEnum::ANY, 0, 64).ok().and_then(|c| c.reply().ok()) else { continue };
                let value = match r.format {
                    8 => format!("{:?}", String::from_utf8_lossy(&r.value)),
                    32 => format!("{:x?}", r.value32().map(|v| v.take(12).collect::<Vec<u32>>()).unwrap_or_default()),
                    _ => format!("{} bytes", r.value.len()),
                };
                println!("  {} ({}) = {}", atom_name(a), atom_name(r.type_), value.chars().take(160).collect::<String>());
            }
        }
    }
}
