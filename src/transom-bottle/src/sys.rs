//! The system calls the sandbox is made of: namespaces, mounts,
//! capabilities, Landlock and seccomp.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

pub fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

fn check(r: libc::c_int, what: &str) -> Result<(), String> {
    if r < 0 { Err(format!("{what}: {}", io::Error::last_os_error())) } else { Ok(()) }
}

pub fn unshare(flags: libc::c_int) -> Result<(), String> {
    check(unsafe { libc::unshare(flags) }, "unshare")
}

/// A namespace's file, opened to join it later (`setns_file`).
pub fn open_ns(path: &str) -> Result<fs::File, String> {
    fs::File::open(path).map_err(|e| format!("{path}: {e}"))
}

pub fn setns_file(f: &fs::File, path: &str, kind: libc::c_int) -> Result<(), String> {
    check(unsafe { libc::setns(f.as_raw_fd(), kind) }, &format!("joining {path}"))
}

/// Maps the caller's own user and group to root inside the new user
/// namespace (the only mapping an unprivileged process may write).
pub fn map_self(uid: u32, gid: u32) -> Result<(), String> {
    fs::write("/proc/self/setgroups", "deny").map_err(|e| format!("setgroups: {e}"))?;
    fs::write("/proc/self/uid_map", format!("0 {uid} 1")).map_err(|e| format!("uid_map: {e}"))?;
    fs::write("/proc/self/gid_map", format!("0 {gid} 1")).map_err(|e| format!("gid_map: {e}"))
}

pub fn mount(src: &str, target: &str, fstype: &str, flags: libc::c_ulong, data: Option<&str>) -> Result<(), String> {
    let (s, t, f) = (cstr(src), cstr(target), cstr(fstype));
    let d = data.map(cstr);
    let r = unsafe {
        libc::mount(
            s.as_ptr(),
            t.as_ptr(),
            if fstype.is_empty() { std::ptr::null() } else { f.as_ptr() },
            flags,
            d.as_ref().map_or(std::ptr::null(), |d| d.as_ptr().cast()),
        )
    };
    check(r, &format!("mounting {target}"))
}

pub fn tmpfs(target: &str, mode: u32) -> Result<(), String> {
    mount("tmpfs", target, "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, Some(&format!("mode={mode:o}")))
}

/// Binds what `fd` (an O_PATH descriptor) refers to onto `target`.
pub fn bind_fd(fd: &OwnedFd, target: &str, read_only: bool) -> Result<(), String> {
    let src = format!("/proc/self/fd/{}", fd.as_raw_fd());
    mount(&src, target, "", libc::MS_BIND | libc::MS_REC, None)?;
    if read_only {
        // A noexec folder stays noexec (a limited account's, R13): the flag
        // is locked for a sandbox, and leaving it out was refused.
        let mut flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_REC;
        let t = cstr(target);
        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(t.as_ptr(), &mut vfs) } == 0 && vfs.f_flag & libc::ST_NOEXEC != 0 {
            flags |= libc::MS_NOEXEC;
        }
        mount("", target, "", flags, None)?;
    }
    Ok(())
}

pub fn detach(target: &str) {
    let t = cstr(target);
    unsafe { libc::umount2(t.as_ptr(), libc::MNT_DETACH) };
}

/// An O_PATH descriptor, so a place can still be reached after something is
/// mounted over it.
pub fn open_path(p: &str) -> Result<OwnedFd, String> {
    let c = cstr(p);
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!("{p}: {}", io::Error::last_os_error()));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Whether an O_PATH descriptor refers to a folder.
pub fn fd_is_dir(fd: &OwnedFd) -> bool {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    unsafe { libc::fstat(fd.as_raw_fd(), &mut st) == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFDIR }
}

/// A mount point at `target` for what `fd` refers to: a folder, or an
/// empty file for anything else (a device, a socket).
pub fn mount_point(target: &str, fd: &OwnedFd) -> Result<(), String> {
    if fd_is_dir(fd) {
        fs::create_dir_all(target).map_err(|e| format!("{target}: {e}"))
    } else {
        if let Some(p) = Path::new(target).parent() {
            fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        fs::File::create(target).map(|_| ()).map_err(|e| format!("{target}: {e}"))
    }
}

/// Gives up every capability for good, before running the program: it can't
/// undo the sandbox's mounts, and running a program as root inside the user
/// namespace doesn't give them back.
pub fn drop_privileges() -> Result<(), String> {
    const SECBIT_NOROOT: libc::c_ulong = 1;
    const SECBIT_NOROOT_LOCKED: libc::c_ulong = 2;
    const SECBIT_NO_SETUID_FIXUP: libc::c_ulong = 4;
    const SECBIT_NO_SETUID_FIXUP_LOCKED: libc::c_ulong = 8;
    const SECBIT_KEEP_CAPS_LOCKED: libc::c_ulong = 32;
    const SECBIT_NO_CAP_AMBIENT_RAISE: libc::c_ulong = 64;
    const SECBIT_NO_CAP_AMBIENT_RAISE_LOCKED: libc::c_ulong = 128;
    let bits = SECBIT_NOROOT | SECBIT_NOROOT_LOCKED | SECBIT_NO_SETUID_FIXUP | SECBIT_NO_SETUID_FIXUP_LOCKED | SECBIT_KEEP_CAPS_LOCKED | SECBIT_NO_CAP_AMBIENT_RAISE | SECBIT_NO_CAP_AMBIENT_RAISE_LOCKED;
    check(unsafe { libc::prctl(libc::PR_SET_SECUREBITS, bits, 0, 0, 0) }, "securebits")?;
    for cap in 0..64 {
        unsafe { libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0) };
    }
    unsafe { libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0) };
    #[repr(C)]
    struct Header {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let h = Header { version: 0x2008_0522, pid: 0 };
    let d = [Data { effective: 0, permitted: 0, inheritable: 0 }, Data { effective: 0, permitted: 0, inheritable: 0 }];
    check(unsafe { libc::syscall(libc::SYS_capset, &h, d.as_ptr()) as libc::c_int }, "capset")?;
    check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }, "no_new_privs")
}

// --- Landlock: what the program may do with files, whatever it can see.

const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
const LANDLOCK_RULE_PATH_BENEATH: libc::c_int = 1;

const FS_EXECUTE: u64 = 1 << 0;
const FS_WRITE_FILE: u64 = 1 << 1;
const FS_READ_FILE: u64 = 1 << 2;
const FS_READ_DIR: u64 = 1 << 3;
const FS_REMOVE_DIR: u64 = 1 << 4;
const FS_REMOVE_FILE: u64 = 1 << 5;
const FS_MAKE_CHAR: u64 = 1 << 6;
const FS_MAKE_DIR: u64 = 1 << 7;
const FS_MAKE_REG: u64 = 1 << 8;
const FS_MAKE_SOCK: u64 = 1 << 9;
const FS_MAKE_FIFO: u64 = 1 << 10;
const FS_MAKE_BLOCK: u64 = 1 << 11;
const FS_MAKE_SYM: u64 = 1 << 12;
const FS_REFER: u64 = 1 << 13;
const FS_TRUNCATE: u64 = 1 << 14;
const FS_IOCTL_DEV: u64 = 1 << 15;
const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
const SCOPE_SIGNAL: u64 = 1 << 1;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

#[repr(C, packed)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

#[derive(Clone, Copy)]
pub enum Access {
    /// Read and run files.
    Read,
    /// Read, run, and change anything.
    Write,
    /// Use device files (read, write, ioctl), but make nothing.
    Devices,
}

/// The Landlock version the kernel offers (0 = none).
pub fn landlock_abi() -> i64 {
    unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<RulesetAttr>(), 0usize, LANDLOCK_CREATE_RULESET_VERSION) }
}

/// Allows only `rules` from here on, for this process and everything it
/// starts. Places outside them can't be read or changed at all. Returns
/// false when the kernel has no Landlock (the mounts still apply).
pub fn landlock(rules: &[(&str, Access)], scope: bool) -> Result<bool, String> {
    let abi = landlock_abi();
    if abi < 1 {
        return Ok(false);
    }
    let read = FS_EXECUTE | FS_READ_FILE | FS_READ_DIR;
    let mut write = read | FS_WRITE_FILE | FS_REMOVE_DIR | FS_REMOVE_FILE | FS_MAKE_DIR | FS_MAKE_REG | FS_MAKE_SOCK | FS_MAKE_FIFO | FS_MAKE_SYM;
    let mut handled = write | FS_MAKE_CHAR | FS_MAKE_BLOCK;
    let mut devices = FS_READ_FILE | FS_WRITE_FILE | FS_READ_DIR;
    if abi >= 2 {
        write |= FS_REFER;
        handled |= FS_REFER;
    }
    if abi >= 3 {
        write |= FS_TRUNCATE;
        devices |= FS_TRUNCATE;
        handled |= FS_TRUNCATE;
    }
    if abi >= 5 {
        write |= FS_IOCTL_DEV;
        devices |= FS_IOCTL_DEV;
        handled |= FS_IOCTL_DEV;
    }
    let attr = RulesetAttr { handled_access_fs: handled, handled_access_net: 0, scoped: if scope && abi >= 6 { SCOPE_ABSTRACT_UNIX_SOCKET | SCOPE_SIGNAL } else { 0 } };
    let size = if abi >= 6 { std::mem::size_of::<RulesetAttr>() } else { 16 };
    let rs = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &attr, size, 0u32) };
    if rs < 0 {
        return Err(format!("landlock: {}", io::Error::last_os_error()));
    }
    let rs = unsafe { OwnedFd::from_raw_fd(rs as i32) };
    for (path, access) in rules {
        let Ok(fd) = open_path(path) else { continue };
        let allowed = match access {
            Access::Read => read,
            Access::Write => write,
            Access::Devices => devices,
        };
        // Files (not folders) may only be given file rights.
        let allowed = if Path::new(path).is_dir() { allowed } else { allowed & (FS_EXECUTE | FS_READ_FILE | FS_WRITE_FILE | FS_TRUNCATE | FS_IOCTL_DEV) };
        let rule = PathBeneath { allowed_access: allowed, parent_fd: fd.as_raw_fd() };
        let r = unsafe { libc::syscall(libc::SYS_landlock_add_rule, rs.as_raw_fd(), LANDLOCK_RULE_PATH_BENEATH, &rule, 0u32) };
        if r < 0 {
            return Err(format!("landlock rule for {path}: {}", io::Error::last_os_error()));
        }
    }
    let r = unsafe { libc::syscall(libc::SYS_landlock_restrict_self, rs.as_raw_fd(), 0u32) };
    if r < 0 {
        return Err(format!("landlock: {}", io::Error::last_os_error()));
    }
    Ok(true)
}

// --- seccomp: system calls a Windows program never needs, refused.

/// Refused with EPERM. Wine and the programs it runs use none of these;
/// most would let a program undo or get round the sandbox.
const REFUSED: &[libc::c_long] = &[
    libc::SYS_mount,
    libc::SYS_umount2,
    libc::SYS_pivot_root,
    libc::SYS_chroot,
    libc::SYS_unshare,
    libc::SYS_setns,
    libc::SYS_move_mount,
    libc::SYS_open_tree,
    libc::SYS_fsopen,
    libc::SYS_fsconfig,
    libc::SYS_fsmount,
    libc::SYS_fspick,
    libc::SYS_mount_setattr,
    libc::SYS_bpf,
    libc::SYS_kexec_load,
    libc::SYS_kexec_file_load,
    libc::SYS_init_module,
    libc::SYS_finit_module,
    libc::SYS_delete_module,
    libc::SYS_keyctl,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_userfaultfd,
    libc::SYS_io_uring_setup,
    libc::SYS_io_uring_enter,
    libc::SYS_io_uring_register,
    libc::SYS_perf_event_open,
    libc::SYS_quotactl,
    libc::SYS_swapon,
    libc::SYS_swapoff,
    libc::SYS_reboot,
    libc::SYS_acct,
    libc::SYS_syslog,
    libc::SYS_open_by_handle_at,
    libc::SYS_name_to_handle_at,
    libc::SYS_settimeofday,
    libc::SYS_clock_settime,
    libc::SYS_clock_adjtime,
    libc::SYS_adjtimex,
    libc::SYS_iopl,
    libc::SYS_ioperm,
];

const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
const AUDIT_ARCH_I386: u32 = 0x4000_0003;
const X32_BIT: u32 = 0x4000_0000;
/// The only 32-bit system calls Wine makes, for 32-bit programs (WoW64):
/// set_thread_area and modify_ldt, through `int $0x80`, to set up their
/// segments. Any other 32-bit call fails (ENOSYS) without running, so the
/// 32-bit numbering can't be used to get round the refused list. (Failing
/// rather than ending the program: Chromium, in the WebView2 runtime's
/// engine, tries such calls and carries on without them.)
const I386_ALLOWED: [u32; 2] = [243, 123];

fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter { code, jt: 0, jf: 0, k }
}

fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

const RET_KILL: u32 = 0x8000_0000; // SECCOMP_RET_KILL_PROCESS
const RET_ERRNO: u32 = 0x0005_0000;
/// For calls in the 32-bit or x32 numbering that aren't allowed.
const RET_ENOSYS: u32 = RET_ERRNO | libc::ENOSYS as u32;
const RET_ALLOW: u32 = 0x7fff_0000;

/// The filter (classic BPF over seccomp_data).
fn filter() -> Vec<libc::sock_filter> {
    use libc::{BPF_ABS, BPF_JEQ, BPF_JGE, BPF_JMP, BPF_JSET, BPF_K, BPF_LD, BPF_RET, BPF_W};
    let (ld, jeq, jge, ret) = ((BPF_LD | BPF_W | BPF_ABS) as u16, (BPF_JMP | BPF_JEQ | BPF_K) as u16, (BPF_JMP | BPF_JGE | BPF_K) as u16, (BPF_RET | BPF_K) as u16);
    let jset = (BPF_JMP | BPF_JSET | BPF_K) as u16;
    let mut f = vec![
        // seccomp_data: nr at 0, arch at 4.
        stmt(ld, 4),
        // x86_64: skip the 32-bit part (7 instructions).
        jump(jeq, AUDIT_ARCH_X86_64, 7, 0),
        // Any architecture but i386: killed.
        jump(jeq, AUDIT_ARCH_I386, 0, 5),
        stmt(ld, 0),
        jump(jeq, I386_ALLOWED[0], 2, 0),
        jump(jeq, I386_ALLOWED[1], 1, 0),
        stmt(ret, RET_ENOSYS),
        stmt(ret, RET_ALLOW),
        stmt(ret, RET_KILL),
        stmt(ld, 0),
        // The x32 ABI: never used, and a way round number checks.
        jump(jge, X32_BIT, 0, 1),
        stmt(ret, RET_ENOSYS),
    ];
    for &nr in REFUSED {
        f.push(jump(jeq, nr as u32, 0, 1));
        f.push(stmt(ret, RET_ERRNO | libc::EPERM as u32));
    }
    // clone3: its flags are in memory, out of a filter's reach, so it
    // fails as if the kernel were older; glibc then uses clone.
    f.push(jump(jeq, libc::SYS_clone3 as u32, 0, 1));
    f.push(stmt(ret, RET_ENOSYS));
    // clone: refused when it asks for new namespaces (a new user namespace
    // would give the program powers over its own network stack and more,
    // where kernel flaws are found; unshare and setns are refused above).
    f.push(jump(jeq, libc::SYS_clone as u32, 0, 3));
    f.push(stmt(ld, 16)); // the flags: args[0], low half
    f.push(jump(jset, CLONE_NAMESPACES, 0, 1));
    f.push(stmt(ret, RET_ERRNO | libc::EPERM as u32));
    f.push(stmt(ret, RET_ALLOW));
    f
}

/// clone's flags for new namespaces (mount, cgroup, UTS, IPC, user, PID,
/// network).
const CLONE_NAMESPACES: u32 = (libc::CLONE_NEWNS | libc::CLONE_NEWCGROUP | libc::CLONE_NEWUTS | libc::CLONE_NEWIPC | libc::CLONE_NEWUSER | libc::CLONE_NEWPID | libc::CLONE_NEWNET) as u32;

pub fn seccomp() -> Result<(), String> {
    let mut f = filter();
    let prog = libc::sock_fprog { len: f.len() as u16, filter: f.as_mut_ptr() };
    check(unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog as *const _ as libc::c_ulong, 0, 0) }, "seccomp")
}

/// Brings up the loopback interface in a new network namespace (all a
/// program without network access gets).
pub fn loopback_up() {
    unsafe {
        let s = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if s < 0 {
            return;
        }
        let mut req: libc::ifreq = std::mem::zeroed();
        for (i, b) in b"lo\0".iter().enumerate() {
            req.ifr_name[i] = *b as libc::c_char;
        }
        if libc::ioctl(s, libc::SIOCGIFFLAGS, &mut req) == 0 {
            req.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
            libc::ioctl(s, libc::SIOCSIFFLAGS, &req);
        }
        libc::close(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the filter as the kernel would, for one system call.
    fn verdict(arch: u32, nr: u32) -> u32 {
        verdict_with(arch, nr, 0)
    }

    fn verdict_with(arch: u32, nr: u32, arg0: u32) -> u32 {
        let f = filter();
        let (mut pc, mut a) = (0usize, 0u32);
        loop {
            let i = f[pc];
            match i.code as u32 {
                c if c == (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u32 => a = match i.k { 4 => arch, 16 => arg0, _ => nr },
                c if c == (libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K) as u32 => {
                    pc += if a & i.k != 0 { i.jt as usize } else { i.jf as usize };
                }
                c if c == (libc::BPF_RET | libc::BPF_K) as u32 => return i.k,
                c if c == (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u32 => {
                    pc += if a == i.k { i.jt as usize } else { i.jf as usize };
                }
                c if c == (libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K) as u32 => {
                    pc += if a >= i.k { i.jt as usize } else { i.jf as usize };
                }
                c => panic!("unexpected instruction {c:#x}"),
            }
            pc += 1;
        }
    }

    #[test]
    fn seccomp_filter() {
        let x64 = AUDIT_ARCH_X86_64;
        assert_eq!(verdict(x64, libc::SYS_read as u32), RET_ALLOW);
        assert_eq!(verdict(x64, libc::SYS_mount as u32), RET_ERRNO | libc::EPERM as u32);
        assert_eq!(verdict(x64, libc::SYS_unshare as u32), RET_ERRNO | libc::EPERM as u32);
        assert_eq!(verdict(x64, X32_BIT | libc::SYS_read as u32), RET_ENOSYS);
        // Wine's two 32-bit calls; i386 mount (21) and anything else fail.
        assert_eq!(verdict(AUDIT_ARCH_I386, 243), RET_ALLOW);
        assert_eq!(verdict(AUDIT_ARCH_I386, 123), RET_ALLOW);
        assert_eq!(verdict(AUDIT_ARCH_I386, 21), RET_ENOSYS);
        assert_eq!(verdict(0xc000_00b7, libc::SYS_read as u32), RET_KILL);
        // Threads and processes, yes; new namespaces, no.
        let thread = (libc::CLONE_VM | libc::CLONE_FS | libc::CLONE_FILES | libc::CLONE_SIGHAND | libc::CLONE_THREAD) as u32;
        assert_eq!(verdict_with(x64, libc::SYS_clone as u32, thread), RET_ALLOW);
        assert_eq!(verdict_with(x64, libc::SYS_clone as u32, libc::SIGCHLD as u32), RET_ALLOW);
        assert_eq!(verdict_with(x64, libc::SYS_clone as u32, (libc::CLONE_NEWUSER | libc::CLONE_NEWNET) as u32), RET_ERRNO | libc::EPERM as u32);
        assert_eq!(verdict(x64, libc::SYS_clone3 as u32), RET_ENOSYS);
        assert_eq!(verdict(x64, libc::SYS_write as u32), RET_ALLOW);
    }
}

/// Started by Wine (the bottle's `xdg-open`, run by winebrowser): Proton's
/// Wine has a seccomp filter of its own that traps every system call made
/// from below 0x700000000000 (to catch Windows programs' direct calls), and
/// programs it starts inherit it, though not its handler. Rust programs
/// can make calls from their own code, loaded low (Jalousie's WebView2
/// engine does); each trapped call is made again from libc, which is above
/// the line. Calls that can't be made again from a signal handler end
/// the program.
pub fn handle_inherited_filter() {
    if unsafe { libc::prctl(libc::PR_GET_SECCOMP, 0, 0, 0, 0) } != 2 {
        return;
    }
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = trapped as extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) as usize;
        act.sa_flags = libc::SA_SIGINFO | libc::SA_NODEFER;
        libc::sigaction(libc::SIGSYS, &act, std::ptr::null_mut());
    }
}

extern "C" fn trapped(_sig: libc::c_int, _info: *mut libc::siginfo_t, ctx: *mut libc::c_void) {
    unsafe {
        let g = &mut (*(ctx as *mut libc::ucontext_t)).uc_mcontext.gregs;
        let nr = g[libc::REG_RAX as usize];
        if matches!(nr, libc::SYS_clone | libc::SYS_clone3 | libc::SYS_fork | libc::SYS_vfork | libc::SYS_execve | libc::SYS_execveat | libc::SYS_rt_sigreturn) {
            let msg = format!("transom-bottle: can't make system call {nr} (Wine's filter)\n");
            libc::write(2, msg.as_ptr().cast(), msg.len());
            libc::signal(libc::SIGSYS, libc::SIG_DFL);
            libc::raise(libc::SIGSYS);
            return;
        }
        // (The caller's errno is left as it was: it expects the answer in RAX.)
        let errno = *libc::__errno_location();
        let r = libc::syscall(nr, g[libc::REG_RDI as usize], g[libc::REG_RSI as usize], g[libc::REG_RDX as usize], g[libc::REG_R10 as usize], g[libc::REG_R8 as usize], g[libc::REG_R9 as usize]);
        g[libc::REG_RAX as usize] = if r == -1 { -(*libc::__errno_location() as i64) } else { r };
        *libc::__errno_location() = errno;
    }
}
