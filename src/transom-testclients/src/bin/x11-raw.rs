//! x11-raw SECONDS: counts the X server's raw input events (XInput 2 raw
//! motion and raw button presses, on the root window, as Wine reads them
//! for Windows programs using Raw Input) for that long, and prints the
//! counts: `RAW motion N buttons N` (R14: Star Trek Online's clicks went
//! astray when Xwayland sent raw buttons but no raw motion).
use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, EventMask, XIEventMask};
use x11rb::protocol::Event;

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let (conn, screen) = x11rb::connect(None).expect("no X display");
    let root = conn.setup().roots[screen].root;
    let v = conn.xinput_xi_query_version(2, 2).expect("XInput 2").reply().expect("XInput 2");
    eprintln!("XInput {}.{}", v.major_version, v.minor_version);
    let mask = XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE;
    conn.xinput_xi_select_events(root, &[EventMask { deviceid: xinput::Device::ALL_MASTER.into(), mask: vec![mask] }]).expect("select").check().expect("select");
    conn.flush().unwrap();
    let (mut motion, mut buttons) = (0u64, 0u64);
    let mut sources: std::collections::BTreeMap<u16, u64> = std::collections::BTreeMap::new();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    while std::time::Instant::now() < until {
        while let Some(ev) = conn.poll_for_event().expect("X connection") {
            match ev {
                Event::XinputRawMotion(e) => {
                    motion += 1;
                    *sources.entry(e.sourceid).or_default() += 1;
                }
                Event::XinputRawButtonPress(_) => buttons += 1,
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    println!("RAW motion {motion} buttons {buttons}");
    // Which device the raw motion came from (Xwayland's relative pointer,
    // or its absolute one), with its axes' mode.
    if let Ok(info) = conn.xinput_xi_query_device(xinput::Device::ALL).map(|c| c.reply()) {
        if let Ok(info) = info {
            for (id, n) in &sources {
                let d = info.infos.iter().find(|d| d.deviceid == *id);
                let name = d.map(|d| String::from_utf8_lossy(&d.name).into_owned()).unwrap_or_default();
                let modes: Vec<String> = d.map(|d| d.classes.iter().filter_map(|c| match &c.data {
                    xinput::DeviceClassData::Valuator(v) => Some(format!("{:?}", v.mode)),
                    _ => None,
                }).collect()).unwrap_or_default();
                println!("SOURCE {id} {name:?} motion {n} axes {}", modes.join(","));
            }
        }
    }
}
