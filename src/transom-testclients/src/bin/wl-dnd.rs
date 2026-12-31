//! wl-dnd COLOUR [drag PATH]: a Wayland window (xdg-shell, 400x300) of one
//! colour, titled "wl-dnd", standing in for another program in the drag and
//! drop tests (tests/vm/explorer-drag-windows.ini). Files dropped on it
//! (text/uri-list) are accepted as a copy and printed, one line each:
//! "wl-dnd: dropped file:///...". With `drag PATH`, pressing the left button
//! in it starts a drag of that file (copy or move), and "wl-dnd: drag ended
//! (ACTION)" is printed when the drop is done or refused.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd};
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

#[derive(Default)]
struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    ddm: Option<wl_data_device_manager::WlDataDeviceManager>,
    device: Option<wl_data_device::WlDataDevice>,
    surface: Option<wl_surface::WlSurface>,
    buffer: Option<wl_buffer::WlBuffer>,
    configured: bool,
    closed: bool,
    /// The file to drag out, if any.
    drag: Option<String>,
    source: Option<wl_data_source::WlDataSource>,
    action: String,
    /// The offer over the window, its mime types and enter serial.
    offer: Option<wl_data_offer::WlDataOffer>,
    mimes: Vec<String>,
    enter_serial: u32,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "xdg_wm_base" => state.wm_base = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, version.min(5), qh, ())),
                "wl_data_device_manager" => state.ddm = Some(registry.bind(name, version.min(3), qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = event {
            if c.contains(wl_seat::Capability::Pointer) {
                seat.get_pointer(qh, ());
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(state: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, button: 0x110, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = event {
            let (Some(_), Some(ddm), Some(dev), Some(surface)) = (&state.drag, &state.ddm, &state.device, &state.surface) else { return };
            let src = ddm.create_data_source(qh, ());
            src.offer("text/uri-list".into());
            src.set_actions(DndAction::Copy | DndAction::Move);
            dev.start_drag(Some(&src), surface, None, serial);
            state.source = Some(src);
            println!("wl-dnd: drag started");
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for State {
    fn event(state: &mut Self, src: &wl_data_source::WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                let mut f = File::from(fd);
                let _ = write!(f, "file://{}\r\n", state.drag.clone().unwrap_or_default());
            }
            wl_data_source::Event::Action { dnd_action: WEnum::Value(a) } => {
                state.action = if a.contains(DndAction::Move) { "move" } else if a.contains(DndAction::Copy) { "copy" } else { "none" }.into();
            }
            wl_data_source::Event::DndFinished => {
                println!("wl-dnd: drag ended ({})", state.action);
                src.destroy();
            }
            wl_data_source::Event::Cancelled => {
                println!("wl-dnd: drag ended (cancelled)");
                src.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(state: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.offer = Some(id);
                state.mimes.clear();
            }
            wl_data_device::Event::Enter { serial, id, .. } => {
                state.enter_serial = serial;
                if let Some(o) = id {
                    let ok = state.mimes.iter().any(|m| m == "text/uri-list");
                    o.accept(serial, ok.then(|| "text/uri-list".to_string()));
                    o.set_actions(if ok { DndAction::Copy } else { DndAction::empty() }, DndAction::Copy);
                    state.offer = Some(o);
                }
            }
            wl_data_device::Event::Motion { .. } => {}
            wl_data_device::Event::Drop => {
                if let Some(o) = state.offer.take() {
                    let mut fds = [0; 2];
                    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } == 0 {
                        let (r, w) = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
                        o.receive("text/uri-list".into(), w.as_fd());
                        drop(w);
                        let _ = conn.flush();
                        let mut text = String::new();
                        let mut r = r;
                        let _ = r.read_to_string(&mut text);
                        for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                            println!("wl-dnd: dropped {l}");
                        }
                    }
                    o.finish();
                    o.destroy();
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(o) = state.offer.take() {
                    o.destroy();
                }
            }
            _ => {}
        }
    }

    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(state: &mut Self, _: &wl_data_offer::WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.mimes.push(mime_type);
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
                s.damage_buffer(0, 0, W, H);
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
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);

const W: i32 = 400;
const H: i32 = 300;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((r, g, b)) = args.first().and_then(|c| transom_testclients::parse_colour(c).ok()) else {
        eprintln!("usage: wl-dnd COLOUR [drag PATH]");
        std::process::exit(2)
    };
    let drag = match args.get(1).map(String::as_str) {
        Some("drag") => args.get(2).cloned(),
        _ => None,
    };
    let conn = Connection::connect_to_env().unwrap_or_else(|e| {
        eprintln!("wl-dnd: cannot connect to the Wayland compositor: {e}");
        std::process::exit(1)
    });
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State { drag, ..State::default() };
    queue.roundtrip(&mut state).expect("roundtrip");
    let (Some(compositor), Some(shm), Some(wm_base), Some(seat), Some(ddm)) = (state.compositor.clone(), state.shm.clone(), state.wm_base.clone(), state.seat.clone(), state.ddm.clone()) else {
        eprintln!("wl-dnd: the compositor lacks a global this needs");
        std::process::exit(1)
    };
    state.device = Some(ddm.get_data_device(&seat, &qh, ()));

    let stride = W * 4;
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/dev/shm".into());
    let path = format!("{dir}/wl-dnd-{}", std::process::id());
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).expect("shm file");
    let _ = std::fs::remove_file(&path);
    let pixel = u32::from_le_bytes([b, g, r, 0xff]).to_le_bytes();
    let row: Vec<u8> = (0..W).flat_map(|_| pixel).collect();
    for _ in 0..H {
        (&file).write_all(&row).expect("fill buffer");
    }
    let pool = shm.create_pool(file.as_fd(), stride * H, &qh, ());
    state.buffer = Some(pool.create_buffer(0, W, H, stride, wl_shm::Format::Xrgb8888, &qh, ()));
    let surface = compositor.create_surface(&qh, ());
    let xs = wm_base.get_xdg_surface(&surface, &qh, ());
    let top = xs.get_toplevel(&qh, ());
    top.set_title("wl-dnd".into());
    top.set_app_id("wl-dnd".into());
    surface.commit();
    state.surface = Some(surface);
    while !state.configured {
        queue.blocking_dispatch(&mut state).expect("dispatch");
    }
    println!("wl-dnd: window shown");
    while !state.closed {
        if queue.blocking_dispatch(&mut state).is_err() {
            break;
        }
    }
}
