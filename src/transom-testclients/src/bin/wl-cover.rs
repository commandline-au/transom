//! wl-cover COLOUR: a hostile program for the secure-prompt test. It covers
//! the whole screen with one colour on the topmost shell layer, asks for the
//! keyboard exclusively, and prints every key it receives ("KEY <code>").
//! The secure prompt must still show over it and keep the keys from it.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

#[derive(Default)]
struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layers: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    seat: Option<wl_seat::WlSeat>,
    surface: Option<wl_surface::WlSurface>,
    size: Option<(u32, u32)>,
    colour: (u8, u8, u8),
    drawn: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "zwlr_layer_shell_v1" => state.layers = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, version.min(5), qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for State {
    fn event(state: &mut Self, ls: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, width, height } = event {
            ls.ack_configure(serial);
            state.size = Some((width, height));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = event {
            if c.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(_: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } = event {
            println!("KEY {key}");
            let _ = std::io::stdout().flush();
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

fn main() {
    let ((r, g, b), _, _) = transom_testclients::args().unwrap_or_else(|e| {
        eprintln!("wl-cover: {e}");
        std::process::exit(2)
    });
    let conn = Connection::connect_to_env().expect("Wayland");
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State { colour: (r, g, b), ..State::default() };
    queue.roundtrip(&mut state).expect("roundtrip");
    let (Some(compositor), Some(layers)) = (state.compositor.clone(), state.layers.clone()) else {
        eprintln!("wl-cover: no layer shell");
        std::process::exit(1)
    };
    let surface = compositor.create_surface(&qh, ());
    let ls = layers.get_layer_surface(&surface, None, zwlr_layer_shell_v1::Layer::Overlay, "wl-cover".into(), &qh, ());
    use zwlr_layer_surface_v1::Anchor;
    ls.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
    ls.set_exclusive_zone(-1);
    ls.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive);
    surface.commit();
    state.surface = Some(surface);
    loop {
        queue.blocking_dispatch(&mut state).expect("dispatch");
        if let (Some((w, h)), false) = (state.size, state.drawn) {
            draw(&mut state, &qh, w, h);
            println!("wl-cover: covering {w}x{h}");
            let _ = std::io::stdout().flush();
        }
    }
}

fn draw(state: &mut State, qh: &QueueHandle<State>, w: u32, h: u32) {
    let (r, g, b) = state.colour;
    let stride = w * 4;
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/dev/shm".into());
    let path = format!("{dir}/wl-cover-{}", std::process::id());
    let file: File = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).expect("shm file");
    let _ = std::fs::remove_file(&path);
    let row: Vec<u8> = std::iter::repeat_n([b, g, r, 0xff], w as usize).flatten().collect();
    let mut f = &file;
    for _ in 0..h {
        f.write_all(&row).expect("fill");
    }
    let pool = state.shm.as_ref().unwrap().create_pool(file.as_fd(), (stride * h) as i32, qh, ());
    let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, wl_shm::Format::Xrgb8888, qh, ());
    let s = state.surface.as_ref().unwrap();
    s.attach(Some(&buffer), 0, 0);
    s.damage_buffer(0, 0, w as i32, h as i32);
    s.commit();
    state.drawn = true;
}
