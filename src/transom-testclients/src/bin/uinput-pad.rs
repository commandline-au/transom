//! uinput-pad: makes a virtual game controller through /dev/uinput, as
//! Steam Input does, and keeps it for the given number of seconds (default
//! 30). For tests/vm/controllers.ini: the controller must be recognised as
//! one and handed to the person at the computer.

use std::os::fd::AsRawFd;

const UI_SET_EVBIT: u64 = 0x4004_5564;
const UI_SET_KEYBIT: u64 = 0x4004_5565;
const UI_SET_ABSBIT: u64 = 0x4004_5567;
const UI_DEV_SETUP: u64 = 0x405c_5503;
const UI_ABS_SETUP: u64 = 0x401c_5504;
const UI_DEV_CREATE: u64 = 0x5501;
const EV_KEY: i32 = 1;
const EV_ABS: i32 = 3;
const BUTTONS: [i32; 8] = [0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b]; // south, east, north, west, tl, tr, select, start

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(30);
    let f = match std::fs::OpenOptions::new().write(true).open("/dev/uinput") {
        Ok(f) => f,
        Err(e) => {
            eprintln!("uinput-pad: /dev/uinput: {e}");
            std::process::exit(1);
        }
    };
    let fd = f.as_raw_fd();
    let io = |req: u64, arg: libc::c_ulong| unsafe { libc::ioctl(fd, req as _, arg) };
    io(UI_SET_EVBIT, EV_KEY as _);
    io(UI_SET_EVBIT, EV_ABS as _);
    for b in BUTTONS {
        io(UI_SET_KEYBIT, b as _);
    }
    for axis in [0u16, 1, 3, 4] {
        io(UI_SET_ABSBIT, axis as _);
        // struct uinput_abs_setup: code u16, padding, then input_absinfo
        // (value, minimum, maximum, fuzz, flat, resolution).
        let mut abs = [0u8; 28];
        abs[0..2].copy_from_slice(&axis.to_ne_bytes());
        abs[8..12].copy_from_slice(&(-32768i32).to_ne_bytes());
        abs[12..16].copy_from_slice(&32767i32.to_ne_bytes());
        unsafe { libc::ioctl(fd, UI_ABS_SETUP as _, abs.as_ptr()) };
    }
    // struct uinput_setup: input_id (bus, vendor, product, version), name[80], ff_effects_max.
    let mut setup = [0u8; 92];
    for (i, v) in [0x03u16, 0x1209, 0x0001, 1].iter().enumerate() {
        setup[i * 2..i * 2 + 2].copy_from_slice(&v.to_ne_bytes());
    }
    let name = b"Transom test pad";
    setup[8..8 + name.len()].copy_from_slice(name);
    if unsafe { libc::ioctl(fd, UI_DEV_SETUP as _, setup.as_ptr()) } < 0 || io(UI_DEV_CREATE, 0) < 0 {
        eprintln!("uinput-pad: making the device failed: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }
    println!("uinput-pad: controller made");
    std::thread::sleep(std::time::Duration::from_secs(secs));
}
