//! clip-text set TEXT | get: puts text on the clipboard (through
//! wlr-data-control, as wl-copy does; it stays to serve it until something
//! else is copied, printing CLIP-SET, then CLIP-REPLACED), or prints the
//! clipboard's text as `CLIP-TEXT <text>` (CLIP-NONE when it has none).
//! For the clipboard history and emoji tests (R15, tests/vm/clipboard.ini).

use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

#[derive(Default)]
struct State {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ZwlrDataControlManagerV1>,
    /// Types of the offer being announced.
    offered: Vec<String>,
    selection: Option<Option<ZwlrDataControlOfferV1>>,
    /// Set: the text this program offers, and whether it was replaced.
    text: String,
    cancelled: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, 1, qh, ())),
                "zwlr_data_control_manager_v1" => state.manager = Some(registry.bind(name, version.min(2), qh, ())),
                _ => {}
            }
        }
    }
}

delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ZwlrDataControlManagerV1);

impl Dispatch<ZwlrDataControlSourceV1, ()> for State {
    fn event(state: &mut Self, _: &ZwlrDataControlSourceV1, event: zwlr_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_data_control_source_v1::Event::Send { fd, .. } => {
                let mut f = std::fs::File::from(fd);
                let _ = f.write_all(state.text.as_bytes());
            }
            zwlr_data_control_source_v1::Event::Cancelled => state.cancelled = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for State {
    fn event(state: &mut Self, _: &ZwlrDataControlOfferV1, event: zwlr_data_control_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offered.push(mime_type);
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for State {
    fn event(state: &mut Self, _: &ZwlrDataControlDeviceV1, event: zwlr_data_control_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { .. } => state.offered.clear(),
            zwlr_data_control_device_v1::Event::Selection { id } => state.selection = Some(id),
            _ => {}
        }
    }
    event_created_child!(State, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let conn = Connection::connect_to_env().expect("no Wayland display");
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut st = State::default();
    queue.roundtrip(&mut st).expect("roundtrip");
    let (Some(seat), Some(mgr)) = (st.seat.clone(), st.manager.clone()) else {
        println!("CLIP-NO-DATA-CONTROL");
        std::process::exit(1);
    };
    let device = mgr.get_data_device(&seat, &qh, ());
    if args.first().map(String::as_str) == Some("set") {
        st.text = args[1..].join(" ");
        let src = mgr.create_data_source(&qh, ());
        for t in ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"] {
            src.offer(t.into());
        }
        device.set_selection(Some(&src));
        conn.flush().expect("flush");
        println!("CLIP-SET");
        while !st.cancelled {
            queue.blocking_dispatch(&mut st).expect("dispatch");
        }
        println!("CLIP-REPLACED");
        return;
    }
    while st.selection.is_none() {
        queue.blocking_dispatch(&mut st).expect("dispatch");
    }
    let Some(Some(offer)) = st.selection.take() else {
        println!("CLIP-NONE");
        return;
    };
    let Some(ty) = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"].into_iter().find(|t| st.offered.iter().any(|o| o == t)) else {
        println!("CLIP-NONE {}", st.offered.join(","));
        return;
    };
    let mut fds = [0i32; 2];
    assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) }, 0, "pipe");
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    offer.receive(ty.into(), w.as_fd());
    conn.flush().expect("flush");
    drop(w);
    let mut data = Vec::new();
    std::fs::File::from(r).read_to_end(&mut data).expect("read");
    println!("CLIP-TEXT {}", String::from_utf8_lossy(&data));
}
