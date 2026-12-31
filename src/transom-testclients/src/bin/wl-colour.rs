//! wl-colour COLOUR [WIDTH HEIGHT]: a Wayland window (xdg-shell) filled with
//! one colour, titled "wl-colour". Runs until killed or closed.

use std::fs::File;
use std::os::fd::AsFd;
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

#[derive(Default)]
struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    surface: Option<wl_surface::WlSurface>,
    buffer: Option<wl_buffer::WlBuffer>,
    configured: bool,
    closed: bool,
    size: (i32, i32),
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "xdg_wm_base" => state.wm_base = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(state: &mut Self, xs: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xs.ack_configure(serial);
            if let (Some(s), Some(b)) = (&state.surface, &state.buffer) {
                s.attach(Some(b), 0, 0);
                s.damage_buffer(0, 0, state.size.0, state.size.1);
                s.commit();
            }
            state.configured = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(state: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Close = event {
            state.closed = true;
        }
    }
}

impl Dispatch<wl_shm::WlShm, ()> for State {
    fn event(_: &mut Self, _: &wl_shm::WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);

fn main() {
    let ((r, g, b), w, h) = transom_testclients::args().unwrap_or_else(|e| {
        eprintln!("wl-colour: {e}");
        std::process::exit(2)
    });
    let conn = Connection::connect_to_env().unwrap_or_else(|e| {
        eprintln!("wl-colour: cannot connect to the Wayland compositor: {e}");
        std::process::exit(1)
    });
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State { size: (w as i32, h as i32), ..State::default() };
    queue.roundtrip(&mut state).expect("roundtrip");
    let (Some(compositor), Some(shm), Some(wm_base)) = (state.compositor.clone(), state.shm.clone(), state.wm_base.clone()) else {
        eprintln!("wl-colour: the compositor lacks wl_compositor, wl_shm or xdg_wm_base");
        std::process::exit(1)
    };

    // One XRGB8888 buffer in shared memory, filled with the colour.
    let stride = w * 4;
    let size = (stride * h) as usize;
    let file: File = tempfile_in_shm();
    let pixel = u32::from_le_bytes([b, g, r, 0xff]).to_le_bytes();
    {
        use std::io::Write;
        let mut row = Vec::with_capacity(stride as usize);
        for _ in 0..w {
            row.extend_from_slice(&pixel);
        }
        let mut f = &file;
        for _ in 0..h {
            f.write_all(&row).expect("fill buffer");
        }
    }
    let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
    state.buffer = Some(pool.create_buffer(0, w as i32, h as i32, stride as i32, wl_shm::Format::Xrgb8888, &qh, ()));

    let surface = compositor.create_surface(&qh, ());
    let xs = wm_base.get_xdg_surface(&surface, &qh, ());
    let top = xs.get_toplevel(&qh, ());
    top.set_title("wl-colour".into());
    top.set_app_id("wl-colour".into());
    surface.commit();
    state.surface = Some(surface);
    while !state.configured {
        queue.blocking_dispatch(&mut state).expect("dispatch");
    }
    println!("wl-colour: window shown");
    while !state.closed {
        if queue.blocking_dispatch(&mut state).is_err() {
            break;
        }
    }
}

/// An empty, already unlinked file in the runtime folder (or /dev/shm), to be
/// filled with the pixels and shared with the compositor.
fn tempfile_in_shm() -> File {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/dev/shm".into());
    let path = format!("{dir}/wl-colour-{}", std::process::id());
    let f = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).expect("shm file");
    let _ = std::fs::remove_file(&path);
    f
}
