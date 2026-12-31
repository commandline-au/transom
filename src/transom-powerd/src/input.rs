//! The power and sleep buttons and the lid switch, read from the kernel's
//! input devices. Devices are only listened to, never taken: the desktop
//! still gets every key.

use std::collections::BTreeMap;
use std::fs;
use std::os::fd::{AsRawFd, OwnedFd, FromRawFd};
use std::path::Path;

const EV_KEY: u16 = 1;
const EV_SW: u16 = 5;
pub const KEY_POWER: u16 = 116;
pub const KEY_SLEEP: u16 = 142;
pub const KEY_SUSPEND: u16 = 205;
const SW_LID: u16 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    PowerButton,
    SleepButton,
    Lid(bool),
}

pub struct Device {
    pub fd: OwnedFd,
    pub name: String,
    pub lid: bool,
}

/// Whether bit `n` is set in a sysfs capability bitmap ("hex words, most
/// significant first", 64 bits each on x86-64).
pub fn has_bit(bitmap: &str, n: usize) -> bool {
    let words: Vec<&str> = bitmap.split_whitespace().collect();
    let idx = n / 64;
    if idx >= words.len() {
        return false;
    }
    let w = u64::from_str_radix(words[words.len() - 1 - idx], 16).unwrap_or(0);
    w & (1 << (n % 64)) != 0
}

/// Opens /dev/input/eventN if it has a power or sleep key or a lid switch.
pub fn open(event: &str) -> Option<Device> {
    let sys = Path::new("/sys/class/input").join(event).join("device");
    let keys = fs::read_to_string(sys.join("capabilities/key")).unwrap_or_default();
    let sw = fs::read_to_string(sys.join("capabilities/sw")).unwrap_or_default();
    let lid = has_bit(&sw, SW_LID as usize);
    let buttons = [KEY_POWER, KEY_SLEEP, KEY_SUSPEND].iter().any(|k| has_bit(&keys, *k as usize));
    if !lid && !buttons {
        return None;
    }
    let path = std::ffi::CString::new(format!("/dev/input/{event}")).ok()?;
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let name = fs::read_to_string(sys.join("name")).unwrap_or_default().trim().to_string();
    Some(Device { fd: unsafe { OwnedFd::from_raw_fd(fd) }, name, lid })
}

/// Every input device worth listening to, by event name.
pub fn scan() -> BTreeMap<String, Device> {
    let mut out = BTreeMap::new();
    if let Ok(e) = fs::read_dir("/dev/input") {
        for e in e.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("event") {
                if let Some(d) = open(&n) {
                    out.insert(n, d);
                }
            }
        }
    }
    out
}

/// Whether the lid is closed now (EVIOCGSW).
pub fn lid_closed(dev: &Device) -> bool {
    let mut bits = [0u8; 8];
    let req = (2u64 << 30) | ((bits.len() as u64) << 16) | (0x45 << 8) | 0x1b;
    let r = unsafe { libc::ioctl(dev.fd.as_raw_fd(), req as _, bits.as_mut_ptr()) };
    r >= 0 && bits[0] & 1 != 0
}

/// Reads what is waiting on a device.
pub fn read(dev: &Device) -> Vec<Event> {
    let mut out = Vec::new();
    let mut buf = [0u8; 24 * 32];
    loop {
        let n = unsafe { libc::read(dev.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        for ev in buf[..n as usize].chunks_exact(24) {
            // struct input_event: timeval (16), type u16, code u16, value i32.
            let kind = u16::from_ne_bytes([ev[16], ev[17]]);
            let code = u16::from_ne_bytes([ev[18], ev[19]]);
            let value = i32::from_ne_bytes([ev[20], ev[21], ev[22], ev[23]]);
            match (kind, code, value) {
                (EV_KEY, KEY_POWER, 1) => out.push(Event::PowerButton),
                (EV_KEY, KEY_SLEEP | KEY_SUSPEND, 1) => out.push(Event::SleepButton),
                (EV_SW, SW_LID, v) => out.push(Event::Lid(v != 0)),
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::has_bit;

    #[test]
    fn bitmaps() {
        // The ACPI power button: only KEY_POWER (116).
        assert!(has_bit("10000000000000 0", 116));
        assert!(!has_bit("10000000000000 0", 142));
        assert!(has_bit("1", 0));
        assert!(!has_bit("", 0));
        // A keyboard bitmap of several words: bit 205 is in the fourth from the right.
        assert!(has_bit("2000 0 0 0", 205));
    }
}
