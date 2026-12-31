//! Thin wrappers over the system calls transom-boot needs: mounts, loop
//! devices, device nodes and the switch into the new root.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

fn cstr(s: &str) -> CString {
    CString::new(s).expect("no NUL in paths")
}

fn last_error(what: &str) -> String {
    format!("{what}: {}", io::Error::last_os_error())
}

fn mount(src: &str, target: &str, fstype: &str, flags: libc::c_ulong, data: Option<&str>) -> Result<(), String> {
    let data = data.map(cstr);
    let rc = unsafe {
        libc::mount(
            cstr(src).as_ptr(),
            cstr(target).as_ptr(),
            cstr(fstype).as_ptr(),
            flags,
            data.as_ref().map_or(std::ptr::null(), |d| d.as_ptr().cast()),
        )
    };
    if rc != 0 {
        return Err(last_error(&format!("mounting {src} ({fstype}) on {target}")));
    }
    Ok(())
}

/// /dev, /proc, /sys and /run inside the initramfs.
pub fn mount_basics() -> Result<(), String> {
    for d in ["/dev", "/proc", "/sys", "/run"] {
        fs::create_dir_all(d).map_err(|e| format!("creating {d}: {e}"))?;
    }
    let nosuid = libc::MS_NOSUID | libc::MS_NOEXEC | libc::MS_NODEV;
    mount("devtmpfs", "/dev", "devtmpfs", libc::MS_NOSUID, Some("mode=0755"))?;
    mount("proc", "/proc", "proc", nosuid, None)?;
    mount("sysfs", "/sys", "sysfs", nosuid, None)?;
    mount("tmpfs", "/run", "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, Some("mode=0755"))?;
    Ok(())
}

/// Mounts read-only, trying each filesystem type in turn.
pub fn mount_readonly(src: &str, target: &str, types: &[&str]) -> Result<(), String> {
    let mut errors = Vec::new();
    for t in types {
        match mount(src, target, t, libc::MS_RDONLY | libc::MS_NODEV | libc::MS_NOSUID, None) {
            Ok(()) => return Ok(()),
            Err(e) => errors.push(e),
        }
    }
    Err(errors.join("; "))
}

/// Whether a console can be written to. A PC's firmware can describe a
/// serial port that has no chip behind it (laptops' docking-station COM
/// ports); the kernel still makes it a console when the command line names
/// it, and every write to it then fails. Its sysfs `type` is 0 (unknown).
fn console_usable(name: &str) -> bool {
    fs::read_to_string(format!("/sys/class/tty/{name}/type")).map_or(true, |t| t.trim() != "0")
}

/// The consoles the kernel writes to, the main one (/dev/console) last.
fn active_consoles() -> Vec<String> {
    fs::read_to_string("/sys/class/tty/console/active").unwrap_or_default().split_whitespace().map(str::to_string).collect()
}

/// The device for talking to the person at the computer: /dev/console,
/// unless the kernel's main console can't be written to; then the first one
/// that can (the screen).
pub fn console_path() -> String {
    let active = active_consoles();
    match active.last() {
        Some(main) if !console_usable(main) => {
            active.iter().find(|n| console_usable(n)).map_or("/dev/tty1".into(), |n| format!("/dev/{n}"))
        }
        _ => "/dev/console".into(),
    }
}

/// Points standard input, output and error (inherited by the real init) at
/// a console that works, when the kernel's main console doesn't. Returns
/// the console used instead, to say so.
pub fn repair_stdio() -> Option<String> {
    let path = console_path();
    if path == "/dev/console" {
        return None;
    }
    let f = fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(&path).ok()?;
    for fd in 0..3 {
        unsafe { libc::dup2(f.as_raw_fd(), fd) };
    }
    Some(format!("{path} (the main console, {}, can't be written to)", active_consoles().last().map_or("?", String::as_str)))
}

/// Waits briefly for devtmpfs to create /dev/<name>.
pub fn ensure_node(name: &str) -> Result<(), String> {
    let path = format!("/dev/{name}");
    for _ in 0..40 {
        if fs::metadata(&path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(format!("{path} did not appear"))
}

const LOOP_CTL_GET_FREE: libc::c_ulong = 0x4C82;
const LOOP_CONFIGURE: libc::c_ulong = 0x4C0A;
const LO_FLAGS_READ_ONLY: u32 = 1;

#[repr(C)]
struct LoopInfo64 {
    device: u64,
    inode: u64,
    rdevice: u64,
    offset: u64,
    sizelimit: u64,
    number: u32,
    encrypt_type: u32,
    encrypt_key_size: u32,
    flags: u32,
    file_name: [u8; 64],
    crypt_name: [u8; 64],
    encrypt_key: [u8; 32],
    init: [u64; 2],
}

#[repr(C)]
struct LoopConfig {
    fd: u32,
    block_size: u32,
    info: LoopInfo64,
    reserved: [u64; 8],
}

/// Attaches a file to a free read-only loop device and returns its path.
pub fn loop_attach(file: &str) -> Result<String, String> {
    let backing = fs::File::open(file).map_err(|e| format!("opening {file}: {e}"))?;
    let control = fs::OpenOptions::new().read(true).write(true).open("/dev/loop-control").map_err(|e| format!("opening /dev/loop-control: {e}"))?;
    let n = unsafe { libc::ioctl(control.as_raw_fd(), LOOP_CTL_GET_FREE as _) };
    if n < 0 {
        return Err(last_error("finding a free loop device"));
    }
    let name = format!("loop{n}");
    ensure_node(&name)?;
    let dev = fs::OpenOptions::new().read(true).write(true).open(format!("/dev/{name}")).map_err(|e| format!("opening /dev/{name}: {e}"))?;
    let mut config: LoopConfig = unsafe { std::mem::zeroed() };
    config.fd = backing.as_raw_fd() as u32;
    config.info.flags = LO_FLAGS_READ_ONLY;
    let tail = file.rsplit('/').next().unwrap_or(file).as_bytes();
    let len = tail.len().min(63);
    config.info.file_name[..len].copy_from_slice(&tail[..len]);
    if unsafe { libc::ioctl(dev.as_raw_fd(), LOOP_CONFIGURE as _, &config) } != 0 {
        return Err(last_error(&format!("attaching {file} to /dev/{name}")));
    }
    Ok(format!("/dev/{name}"))
}

pub fn mknod_block(path: &str, dev: u64) -> Result<(), String> {
    if unsafe { libc::mknod(cstr(path).as_ptr(), libc::S_IFBLK | 0o600, dev as libc::dev_t) } != 0 {
        return Err(last_error(&format!("creating {path}")));
    }
    Ok(())
}

/// Moves the basic mounts into `newroot`, makes it the root and runs `init`.
pub fn switch_root(newroot: &str, init: &str) -> Result<(), String> {
    for d in ["/dev", "/proc", "/sys", "/run"] {
        let target = format!("{newroot}{d}");
        if fs::metadata(&target).is_err() {
            return Err(format!("the system image has no {d} folder"));
        }
        mount(d, &target, "", libc::MS_MOVE, None)?;
    }
    // Free the initramfs memory: this program is its only file.
    let _ = fs::remove_file("/init");
    let root = cstr(newroot);
    unsafe {
        if libc::chdir(root.as_ptr()) != 0 {
            return Err(last_error("entering the new root"));
        }
    }
    mount(".", "/", "", libc::MS_MOVE, None)?;
    let dot = cstr(".");
    let slash = cstr("/");
    unsafe {
        if libc::chroot(dot.as_ptr()) != 0 || libc::chdir(slash.as_ptr()) != 0 {
            return Err(last_error("switching to the new root"));
        }
    }
    let prog = cstr(init);
    let argv = [prog.as_ptr(), std::ptr::null()];
    unsafe { libc::execv(prog.as_ptr(), argv.as_ptr()) };
    Err(last_error(&format!("starting {init}")))
}
