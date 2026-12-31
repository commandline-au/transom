//! Thin wrappers over the system calls transom-init needs.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn cstr(s: &str) -> CString {
    CString::new(s).expect("no NUL in path")
}

fn check(r: libc::c_int, what: &str) -> Result<(), String> {
    if r != 0 {
        return Err(format!("{what}: {}", io::Error::last_os_error()));
    }
    Ok(())
}

pub fn mount(src: &str, target: &str, fstype: &str, flags: libc::c_ulong, data: Option<&str>) -> Result<(), String> {
    let (s, t, f) = (cstr(src), cstr(target), cstr(fstype));
    let d = data.map(cstr);
    let r = unsafe { libc::mount(s.as_ptr(), t.as_ptr(), f.as_ptr(), flags, d.as_ref().map_or(std::ptr::null(), |d| d.as_ptr().cast())) };
    check(r, &format!("mounting {target}"))
}

pub fn umount(target: &str) -> Result<(), String> {
    let t = cstr(target);
    check(unsafe { libc::umount2(t.as_ptr(), 0) }, &format!("unmounting {target}"))
}

/// Remounts a mount point read-only (used when it can't be unmounted at shutdown).
pub fn remount_readonly(target: &str) -> Result<(), String> {
    mount("", target, "", libc::MS_REMOUNT | libc::MS_RDONLY, None)
}

/// Whether something is mounted exactly at `target`.
pub fn is_mounted(target: &str) -> bool {
    fs::read_to_string("/proc/self/mountinfo")
        .map(|t| t.lines().any(|l| l.split(' ').nth(4) == Some(target)))
        .unwrap_or(false)
}

/// Where disks are mounted (a /dev source: partitions, opened encrypted
/// disks), in mount order, without / and the system medium (/run/medium,
/// under the running system's image, read-only). Paths as mountinfo writes
/// them, unescaped.
pub fn disk_mounts() -> Vec<String> {
    let text = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let target = f.get(4)?;
            let dash = f.iter().position(|x| *x == "-")?;
            let source = f.get(dash + 2)?;
            (source.starts_with("/dev/") && *target != "/" && *target != "/run/medium").then(|| unescape_mount(target))
        })
        .collect()
}

/// A mountinfo path: `\040` and the like are the characters they stand for.
fn unescape_mount(p: &str) -> String {
    let b = p.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Mounts `fstype` at `target` unless something is already there.
pub fn ensure_mount(src: &str, target: &str, fstype: &str, flags: libc::c_ulong, data: Option<&str>) -> Result<(), String> {
    if is_mounted(target) {
        return Ok(());
    }
    fs::create_dir_all(target).map_err(|e| format!("creating {target}: {e}"))?;
    mount(src, target, fstype, flags, data)
}

/// Blocks the signals transom-init handles and returns a signalfd for them.
pub fn signalfd(signals: &[libc::c_int]) -> Result<OwnedFd, String> {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for &s in signals {
            libc::sigaddset(&mut set, s);
        }
        check(libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()), "blocking signals")?;
        let fd = libc::signalfd(-1, &set, libc::SFD_NONBLOCK | libc::SFD_CLOEXEC);
        if fd < 0 {
            return Err(format!("signalfd: {}", io::Error::last_os_error()));
        }
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

/// Reads pending signals from a signalfd.
pub fn read_signals(fd: &OwnedFd) -> Vec<libc::c_int> {
    let mut out = Vec::new();
    loop {
        let mut info: libc::signalfd_siginfo = unsafe { std::mem::zeroed() };
        let n = unsafe { libc::read(fd.as_raw_fd(), (&mut info as *mut libc::signalfd_siginfo).cast(), std::mem::size_of::<libc::signalfd_siginfo>()) };
        if n != std::mem::size_of::<libc::signalfd_siginfo>() as isize {
            return out;
        }
        out.push(info.ssi_signo as libc::c_int);
    }
}

/// A pipe whose ends are closed on exec; the write end is made inheritable by
/// the child through dup2 onto its stdout/stderr.
pub fn pipe() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0; 2];
    check(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) }, "creating a pipe")?;
    unsafe {
        libc::fcntl(fds[0], libc::F_SETFL, libc::O_NONBLOCK);
        Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

/// One waitpid(-1, WNOHANG) result: pid and raw status.
pub fn reap() -> Option<(i32, libc::c_int)> {
    let mut status = 0;
    let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
    (pid > 0).then_some((pid, status))
}

/// Whether this process still has children (running or waiting to be reaped).
pub fn has_children() -> bool {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::waitid(libc::P_ALL, 0, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
    !(r < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD))
}

/// "exited with code 3", "killed by signal 9 (KILL)".
pub fn describe_status(status: libc::c_int) -> (bool, String) {
    if libc::WIFEXITED(status) {
        let code = libc::WEXITSTATUS(status);
        (code == 0, if code == 0 { "finished".into() } else { format!("exited with code {code}") })
    } else if libc::WIFSIGNALED(status) {
        let sig = libc::WTERMSIG(status);
        (false, format!("killed by signal {sig} ({})", signal_name(sig)))
    } else {
        (false, format!("ended with status {status}"))
    }
}

pub fn signal_name(sig: libc::c_int) -> &'static str {
    match sig {
        libc::SIGHUP => "HUP",
        libc::SIGINT => "INT",
        libc::SIGQUIT => "QUIT",
        libc::SIGILL => "ILL",
        libc::SIGABRT => "ABRT",
        libc::SIGBUS => "BUS",
        libc::SIGFPE => "FPE",
        libc::SIGKILL => "KILL",
        libc::SIGSEGV => "SEGV",
        libc::SIGPIPE => "PIPE",
        libc::SIGTERM => "TERM",
        _ => "?",
    }
}

pub fn kill(pid: i32, sig: libc::c_int) {
    unsafe { libc::kill(pid, sig) };
}

pub fn sethostname(name: &str) -> Result<(), String> {
    check(unsafe { libc::sethostname(name.as_ptr().cast(), name.len()) }, "setting the host name")
}

/// Brings up the loopback interface (lo).
pub fn loopback_up() -> Result<(), String> {
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        let mut req: libc::ifreq = std::mem::zeroed();
        for (i, b) in b"lo".iter().enumerate() {
            req.ifr_name[i] = *b as libc::c_char;
        }
        let r = if libc::ioctl(fd, libc::SIOCGIFFLAGS, &mut req) == 0 {
            req.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
            libc::ioctl(fd, libc::SIOCSIFFLAGS, &req)
        } else {
            -1
        };
        let err = io::Error::last_os_error();
        libc::close(fd);
        if r != 0 {
            return Err(err.to_string());
        }
    }
    Ok(())
}

pub fn sync() {
    unsafe { libc::sync() };
}

pub fn reboot(cmd: libc::c_int) -> ! {
    unsafe { libc::reboot(cmd) };
    // reboot() only returns on failure; PID 1 must not exit.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

/// Ctrl-Alt-Del sends SIGINT to process 1 instead of rebooting at once.
pub fn disable_ctrl_alt_del() {
    unsafe { libc::reboot(libc::RB_DISABLE_CAD) };
}

/// The current time in UTC as "2026-10-18 04:31:07".
pub fn timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Writes a message to the system console (screen and serial port).
pub fn console(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new().write(true).open(console_path()) {
        let _ = writeln!(f, "transom-init: {msg}");
    }
}

/// Whether a console can be written to. A PC's firmware can describe a
/// serial port with no chip behind it (laptops' docking-station COM ports);
/// the kernel still makes it a console when the command line names it, and
/// every write to it fails. Its sysfs `type` is then 0 (unknown). The same
/// rule as transom-boot's.
pub fn console_usable(name: &str) -> bool {
    fs::read_to_string(format!("/sys/class/tty/{name}/type")).map_or(true, |t| t.trim() != "0")
}

/// The consoles the kernel writes to, the main one (/dev/console) last.
pub fn active_consoles() -> Vec<String> {
    fs::read_to_string("/sys/class/tty/console/active").unwrap_or_default().split_whitespace().map(str::to_string).collect()
}

/// The device for talking to the person at the computer: /dev/console,
/// unless the kernel's main console can't be written to; then the first one
/// that can (the screen).
pub fn console_path() -> String {
    let active = active_consoles();
    match active.last() {
        Some(main) if !console_usable(main) => active.iter().find(|n| console_usable(n)).map_or("/dev/tty1".into(), |n| format!("/dev/{n}")),
        _ => "/dev/console".into(),
    }
}

/// Becomes `uid`:`gid` (no supplementary groups) keeping the capabilities in
/// `caps` (a bit mask of capability numbers below 32), as ambient
/// capabilities, so the program run next has them too. Only system calls:
/// it runs between fork and exec.
pub fn drop_to_keeping(uid: u32, gid: u32, caps: u32) -> std::io::Result<()> {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let err = || std::io::Error::last_os_error();
    unsafe {
        if libc::prctl(libc::PR_SET_KEEPCAPS, 1, 0, 0, 0) != 0 || libc::setgroups(0, std::ptr::null()) != 0 || libc::setgid(gid) != 0 || libc::setuid(uid) != 0 {
            return Err(err());
        }
        let header = Header { version: 0x2008_0522, pid: 0 };
        let data = [Data { effective: caps, permitted: caps, inheritable: caps }, Data { effective: 0, permitted: 0, inheritable: 0 }];
        if libc::syscall(libc::SYS_capset, &header as *const Header, data.as_ptr()) != 0 {
            return Err(err());
        }
        for c in 0..32 {
            if caps & (1 << c) != 0 && libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_RAISE, c as libc::c_ulong, 0, 0) != 0 {
                return Err(err());
            }
        }
    }
    Ok(())
}

/// Lets this process (and what it runs) read only below the paths given and
/// change only below those marked writable, from here on (Landlock), with
/// no new privileges; a path that doesn't exist is skipped. Without
/// Landlock in the kernel nothing is restricted. Only system calls: it runs
/// between fork and exec.
pub fn landlock(places: &[(std::ffi::CString, bool)]) -> std::io::Result<()> {
    #[repr(C)]
    struct Attr {
        fs: u64,
    }
    #[repr(C, packed)]
    struct Beneath {
        allowed: u64,
        parent: i32,
    }
    let err = || std::io::Error::last_os_error();
    unsafe {
        let abi = libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<Attr>(), 0usize, 1u32);
        if abi < 1 {
            return Ok(());
        }
        // Execute, read file, read dir; write adds writing, removing and making
        // files, folders, sockets, pipes and links (and REFER, TRUNCATE with
        // later Landlock versions).
        let read: u64 = 1 | 1 << 2 | 1 << 3;
        let mut write: u64 = read | 1 << 1 | 1 << 4 | 1 << 5 | 1 << 7 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 12;
        let mut handled: u64 = write | 1 << 6 | 1 << 11;
        if abi >= 2 {
            write |= 1 << 13;
            handled |= 1 << 13;
        }
        if abi >= 3 {
            write |= 1 << 14;
            handled |= 1 << 14;
        }
        let attr = Attr { fs: handled };
        let rs = libc::syscall(libc::SYS_landlock_create_ruleset, &attr as *const Attr, std::mem::size_of::<Attr>(), 0u32);
        if rs < 0 {
            return Err(err());
        }
        let rs = rs as i32;
        for (path, writable) in places {
            let fd = libc::open(path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC);
            if fd < 0 {
                continue;
            }
            let mut st: libc::stat = std::mem::zeroed();
            let is_dir = libc::fstat(fd, &mut st) == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
            let mut allowed = if *writable { write } else { read };
            if !is_dir {
                // Files take only file rights: execute, read, write, truncate.
                allowed &= 1 | 1 << 1 | 1 << 2 | 1 << 14;
            }
            let rule = Beneath { allowed, parent: fd };
            let r = libc::syscall(libc::SYS_landlock_add_rule, rs, 1i32, &rule as *const Beneath, 0u32);
            libc::close(fd);
            if r < 0 {
                return Err(err());
            }
        }
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || libc::syscall(libc::SYS_landlock_restrict_self, rs, 0u32) != 0 {
            return Err(err());
        }
        libc::close(rs);
    }
    Ok(())
}

/// System calls a service never needs, refused with EPERM when its
/// settings say `seccomp = strict` (docs/hardening.md): changing mounts,
/// loading kernels or modules, BPF, tracing other processes, io_uring,
/// swap, rebooting, raw I/O ports and the like. Left out on purpose:
/// setting the clock (chrony), the kernel keyring (iwd), chroot (dhcpcd).
const SERVICE_REFUSED: &[libc::c_long] = &[
    libc::SYS_mount, libc::SYS_umount2, libc::SYS_pivot_root, libc::SYS_move_mount, libc::SYS_open_tree, libc::SYS_fsopen,
    libc::SYS_fsconfig, libc::SYS_fsmount, libc::SYS_fspick, libc::SYS_mount_setattr, libc::SYS_setns, libc::SYS_bpf,
    libc::SYS_kexec_load, libc::SYS_kexec_file_load, libc::SYS_init_module, libc::SYS_finit_module, libc::SYS_delete_module,
    libc::SYS_userfaultfd, libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register,
    libc::SYS_perf_event_open, libc::SYS_quotactl, libc::SYS_swapon, libc::SYS_swapoff, libc::SYS_reboot, libc::SYS_acct,
    libc::SYS_syslog, libc::SYS_open_by_handle_at, libc::SYS_name_to_handle_at, libc::SYS_iopl, libc::SYS_ioperm,
    libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_kcmp, libc::SYS_lookup_dcookie,
    libc::SYS_vhangup,
];

/// The seccomp filter for `seccomp = strict` services (classic BPF over
/// seccomp_data): x86-64 only (32-bit and x32 calls fail with ENOSYS),
/// the refused calls fail with EPERM, the rest run. Built before the fork.
pub fn service_filter() -> Vec<libc::sock_filter> {
    use libc::{BPF_ABS, BPF_JEQ, BPF_JGE, BPF_JMP, BPF_K, BPF_LD, BPF_RET, BPF_W};
    let st = |code: u32, k: u32| libc::sock_filter { code: code as u16, jt: 0, jf: 0, k };
    let jmp = |code: u32, k: u32, jt: u8, jf: u8| libc::sock_filter { code: code as u16, jt, jf, k };
    let (ld, jeq, jge, ret) = (BPF_LD | BPF_W | BPF_ABS, BPF_JMP | BPF_JEQ | BPF_K, BPF_JMP | BPF_JGE | BPF_K, BPF_RET | BPF_K);
    const ERRNO: u32 = 0x0005_0000;
    const ALLOW: u32 = 0x7fff_0000;
    let mut f = vec![
        st(ld, 4),
        jmp(jeq, 0xc000_003e, 1, 0),
        st(ret, ERRNO | libc::ENOSYS as u32),
        st(ld, 0),
        jmp(jge, 0x4000_0000, 0, 1),
        st(ret, ERRNO | libc::ENOSYS as u32),
    ];
    for &nr in SERVICE_REFUSED {
        f.push(jmp(jeq, nr as u32, 0, 1));
        f.push(st(ret, ERRNO | libc::EPERM as u32));
    }
    f.push(st(ret, ALLOW));
    f
}

/// Installs a filter made by service_filter (between fork and exec: only
/// system calls), with no new privileges.
pub fn install_filter(f: &mut [libc::sock_filter]) -> std::io::Result<()> {
    let prog = libc::sock_fprog { len: f.len() as u16, filter: f.as_mut_ptr() };
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog as *const _ as libc::c_ulong, 0, 0) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}


#[cfg(test)]
mod tests {
    #[test]
    fn mountinfo_paths() {
        assert_eq!(super::unescape_mount("/volumes/My\\040Drive"), "/volumes/My Drive");
        assert_eq!(super::unescape_mount("/data"), "/data");
        assert_eq!(super::unescape_mount("/a\\04"), "/a\\04");
    }
}
