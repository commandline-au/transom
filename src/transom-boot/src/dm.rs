//! Creating a device-mapper device (here: dm-verity) through the kernel's
//! ioctl interface, without needing cryptsetup/libdevmapper in the initramfs.

use std::fs;
use std::os::fd::AsRawFd;

const DM_IOCTL_SIZE: usize = 312;
const DM_TARGET_SPEC_SIZE: usize = 40;
const DM_READONLY_FLAG: u32 = 1 << 0;

const fn dm_iowr(nr: u64) -> u64 {
    (3 << 30) | ((DM_IOCTL_SIZE as u64) << 16) | (0xfd << 8) | nr
}
const DM_DEV_CREATE: u64 = dm_iowr(3);
const DM_DEV_SUSPEND: u64 = dm_iowr(6);
const DM_TABLE_LOAD: u64 = dm_iowr(9);

/// A struct dm_ioctl header (plus payload) in a byte buffer, built by hand so
/// the layout matches <linux/dm-ioctl.h> exactly.
fn header(name: &str, flags: u32, payload: &[u8], targets: u32) -> Vec<u8> {
    let mut buf = vec![0u8; DM_IOCTL_SIZE + payload.len()];
    let put32 = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    put32(&mut buf, 0, 4); // version 4.0.0
    let size = buf.len() as u32;
    put32(&mut buf, 12, size); // data_size
    put32(&mut buf, 16, DM_IOCTL_SIZE as u32); // data_start
    put32(&mut buf, 20, targets); // target_count
    put32(&mut buf, 28, flags);
    buf[48..48 + name.len()].copy_from_slice(name.as_bytes()); // name[128] after dev (u64 at 40)
    buf[DM_IOCTL_SIZE..].copy_from_slice(payload);
    buf
}

fn call(control: &fs::File, cmd: u64, buf: &mut [u8], what: &str) -> Result<(), String> {
    if unsafe { libc::ioctl(control.as_raw_fd(), cmd as _, buf.as_mut_ptr()) } != 0 {
        return Err(format!("{what}: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// Creates a read-only device-mapper device with one target and activates it.
/// Returns the device number (dev_t) of the new device.
pub fn create_readonly(name: &str, sectors: u64, target: &str, params: &str) -> Result<u64, String> {
    let control = fs::OpenOptions::new().read(true).write(true).open("/dev/mapper/control").map_err(|e| format!("opening /dev/mapper/control: {e}"))?;

    let mut create = header(name, 0, &[], 0);
    call(&control, DM_DEV_CREATE, &mut create, "creating the verity device")?;

    let mut spec = vec![0u8; DM_TARGET_SPEC_SIZE];
    spec[8..16].copy_from_slice(&sectors.to_ne_bytes()); // length (sector_start = 0)
    spec[24..24 + target.len()].copy_from_slice(target.as_bytes());
    spec.extend_from_slice(params.as_bytes());
    spec.push(0);
    while spec.len() % 8 != 0 {
        spec.push(0);
    }
    let mut load = header(name, DM_READONLY_FLAG, &spec, 1);
    call(&control, DM_TABLE_LOAD, &mut load, "loading the verity table (wrong root hash, salt or block count?)")?;

    let mut resume = header(name, 0, &[], 0);
    call(&control, DM_DEV_SUSPEND, &mut resume, "activating the verity device")?;
    Ok(u64::from_ne_bytes(resume[40..48].try_into().unwrap()))
}
