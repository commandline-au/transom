//! clip-png OUT: writes the clipboard's image/png (through
//! wlr-data-control, as wl-paste does) to OUT and prints
//! `CLIP-PNG <bytes> <types offered>`, or `CLIP-NONE <types offered>` when
//! the clipboard holds no PNG. For the screenshot tests
//! (tests/vm/screenshot.ini).

use std::io::Read;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
};

#[derive(Default)]
struct State {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ZwlrDataControlManagerV1>,
    /// Types of the offer being announced.
    offered: Vec<String>,
    selection: Option<Option<ZwlrDataControlOfferV1>>,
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
    let out = std::env::args().nth(1).expect("usage: clip-png OUT");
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
    let _device = mgr.get_data_device(&seat, &qh, ());
    while st.selection.is_none() {
        queue.blocking_dispatch(&mut st).expect("dispatch");
    }
    let types = st.offered.join(",");
    let Some(Some(offer)) = st.selection.take() else {
        println!("CLIP-NONE (empty)");
        return;
    };
    if !st.offered.iter().any(|t| t == "image/png") {
        println!("CLIP-NONE {types}");
        return;
    }
    let mut fds = [0i32; 2];
    assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) }, 0, "pipe");
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    offer.receive("image/png".into(), w.as_fd());
    conn.flush().expect("flush");
    drop(w);
    let mut data = Vec::new();
    std::fs::File::from(r).read_to_end(&mut data).expect("read");
    std::fs::write(&out, &data).expect("write");
    println!("CLIP-PNG {} {types}", data.len());
}
