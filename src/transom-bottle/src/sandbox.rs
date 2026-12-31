//! Running a program in a bottle (design 5.1, docs/bottles.md).
//!
//! The first program run in a bottle builds its sandbox: new user, mount
//! and process namespaces (and a network one with only loopback when the
//! bottle has no network access), in which:
//!
//! - `/apps` holds only this bottle, as the person's copy-on-write layer
//!   (fuse-overlayfs) over the installed bottle, so whatever the program
//!   writes lands in their profile;
//! - `/users` holds only the person's folders the bottle may see;
//! - `/volumes` (other drives) is there only if it may use them, and
//!   `/data`, `/config` and `/mnt` aren't there at all;
//! - `/run` and `/dev` are new, with only the sockets and devices it
//!   needs (sound through the sound server's restricted socket for
//!   bottles, never PipeWire's own; scanners among them: USB ones SANE knows, and, with the
//!   network, a filtered system bus that carries only Avahi, which network
//!   scanners are found with).
//!
//! The program then runs with no capabilities, under Landlock (it can't
//! reach past those places) and seccomp (no mounting, namespaces, kernel
//! modules ...). The sandbox's first process is the namespace's init: it
//! lasts while anything runs there, and later programs in the same bottle
//! join it rather than mounting the layer a second time.

use crate::sys::{self, Access};
use std::fs;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use transom_config::bottle::{Folder, Permissions};

/// The sound server's socket for bottles, in the session's runtime folder
/// (pipewire-pulse's `unix:bottle` address, set in recipes/pipewire).
pub const PULSE_BOTTLE: &str = "pulse/bottle";

/// What the bottle folder is made of.
#[derive(Clone)]
pub enum Source {
    /// An installed bottle with this person's layer over it.
    Layered { lower: PathBuf, layer: PathBuf },
    /// A folder used as it is (a bottle being installed, in the person's
    /// own profile).
    Direct(PathBuf),
}

#[derive(Clone)]
pub struct Plan {
    pub id: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
    /// A game draws at the size it chooses: the screen's scale isn't put on it.
    pub game: bool,
    pub source: Source,
    pub permissions: Permissions,
    /// Extra places it may read (the folder an installer is in).
    pub read_only: Vec<PathBuf>,
    /// Folders it may change wherever they are (a portable program's own,
    /// outside the folders bottles see: portable.rs).
    pub writable: Vec<PathBuf>,
    /// Its drive letters and where each is: the system's (`/volumes/D`)
    /// when it may use them, an installer's own folder while it installs.
    pub drives: Vec<(char, PathBuf)>,
    pub env: Vec<(String, String)>,
    /// Inside the sandbox.
    pub cwd: PathBuf,
    pub argv: Vec<String>,
    /// The program's output, unless it is run from a terminal (then it goes
    /// there; the kernel lets no program type into a terminal it was given,
    /// CONFIG_LEGACY_TIOCSTI being off).
    pub log: PathBuf,
    pub console: bool,
    /// The person's folders as empty ones of the sandbox's own, not theirs
    /// (bringing the prefix up to date, refresh.rs: Wine's update makes
    /// folders in Documents and Pictures, which would land in the real ones).
    pub scratch_folders: bool,
}

/// The bottle folder inside the sandbox.
pub fn inside(id: &str) -> PathBuf {
    Path::new(transom_config::bottle::APPS).join(id)
}

fn runtime_dir(uid: u32) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    base.join("transom-bottle")
}

/// The init of a running bottle, from its pid file, if it's still there.
fn running(plan: &Plan) -> Option<i32> {
    let file = runtime_dir(plan.uid).join(format!("{}.pid", plan.id));
    let pid: i32 = fs::read_to_string(&file).ok()?.trim().parse().ok()?;
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let uid_ok = status.lines().any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some(&plan.uid.to_string()));
    let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    // And in this bottle's cgroup: after End task the pid file stays, and
    // its number may since belong to another bottle's init, which a program
    // must not join (it would get that bottle's permissions).
    let want = format!("/bottle-{}", plan.id);
    let cgroup_ok = fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|c| c.lines().any(|l| l.strip_prefix("0::").is_some_and(|p| p.ends_with(&want) || p.contains(&format!("{want}/")))));
    (uid_ok && cgroup_ok && comm.trim() == "transom-bottle").then_some(pid)
}

/// Runs the plan's program in the bottle, building the sandbox or joining
/// the one already running. Returns the program's exit status.
pub fn run(plan: &Plan) -> Result<i32, String> {
    join_cgroup(&plan.id);
    let rt = runtime_dir(plan.uid);
    fs::create_dir_all(&rt).map_err(|e| format!("{}: {e}", rt.display()))?;
    let _ = fs::set_permissions(&rt, fs::Permissions::from_mode(0o700));
    // One start at a time per bottle, so two never mount the same layer.
    let lock = start_lock(plan, &rt)?;
    if let Some(pid) = running(plan) {
        // The lock is kept until the program is inside the bottle: its init
        // ends only while holding it, so it can't end under a program that
        // is joining (which the kernel then ended with it).
        return join(plan, pid, lock);
    }
    let mut upkeep = upkeep(plan);
    if upkeep.refresh.refresh {
        // Brought up to date for this Wine build first, on its own
        // (refresh.rs); then the program starts as usual.
        bring_up_to_date(plan, &rt, lock, &upkeep);
        let lock = start_lock(plan, &rt)?;
        if let Some(pid) = running(plan) {
            return join(plan, pid, lock);
        }
        upkeep = self::upkeep(plan);
        return start(plan, &rt, lock, &upkeep);
    }
    start(plan, &rt, lock, &upkeep)
}

fn start_lock(plan: &Plan, rt: &Path) -> Result<fs::File, String> {
    let lock = fs::File::create(rt.join(format!("{}.lock", plan.id))).map_err(|e| e.to_string())?;
    unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) };
    Ok(lock)
}

/// Brings a bottle that isn't running up to date for this Wine build, if
/// it needs it (refresh.rs), and waits until that has ended. For the
/// shared base of portable programs (portable.rs).
pub fn refresh(plan: &Plan) -> Result<(), String> {
    join_cgroup(&plan.id);
    let rt = runtime_dir(plan.uid);
    fs::create_dir_all(&rt).map_err(|e| format!("{}: {e}", rt.display()))?;
    let lock = start_lock(plan, &rt)?;
    if running(plan).is_some() {
        return Ok(());
    }
    let upkeep = upkeep(plan);
    if upkeep.refresh.refresh {
        bring_up_to_date(plan, &rt, lock, &upkeep);
    }
    Ok(())
}

/// Wine's own start-up brings the prefix up to date (its timestamp gone):
/// plain wineboot, what every Wine start runs, in the bottle's sandbox with
/// its layer but without the person's folders, drives or network: Wine's
/// update makes folders in the profile's Documents and Pictures (Proton's
/// Music, Videos, Templates ... and Screenshots), which would otherwise
/// land in the person's own. Its messages go to refresh.log beside the
/// bottle's run.log. Returns once the bottle has ended.
fn bring_up_to_date(plan: &Plan, rt: &Path, lock: fs::File, upkeep: &Upkeep) {
    let mut r = plan.clone();
    r.argv = vec!["/usr/bin/wine".into(), "wineboot".into()];
    r.cwd = inside(&plan.id);
    r.console = false;
    r.log = plan.log.with_file_name("refresh.log");
    r.drives = Vec::new();
    r.read_only = Vec::new();
    r.writable = Vec::new();
    r.permissions.network = false;
    r.permissions.drives = false;
    r.permissions.controllers = false;
    r.permissions.webcam = false;
    r.scratch_folders = true;
    let started = Instant::now();
    match start(&r, rt, lock, upkeep) {
        Ok(_) => {
            wait_ended(&r);
            eprintln!("transom-bottle: {} was brought up to date for this Wine in {:.1} s", plan.id, started.elapsed().as_secs_f64());
        }
        Err(e) => eprintln!("transom-bottle: {} couldn't be brought up to date for this Wine: {e} (see {})", plan.id, r.log.display()),
    }
}

/// Moves this process (and so the program) into a cgroup of its own inside
/// the person's session, `bottle-<id>`, which `transom ps` and Task Manager
/// name. Outside a session (an SSH shell), it stays where it is.
fn join_cgroup(id: &str) {
    transom_config::session::join_program(&format!("bottle-{id}"));
}

/// Waits until nothing runs in the bottle any more (an installer that
/// started a second program and left, Wine's server lingering).
pub fn wait_ended(plan: &Plan) {
    while running(plan).is_some() {
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn pipe() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn write_msg(fd: &OwnedFd, msg: &str) {
    let mut f = unsafe { fs::File::from_raw_fd(libc::dup(fd.as_raw_fd())) };
    let _ = f.write_all(msg.as_bytes());
}

/// One line from a pipe. Not to the end: the bottle's own processes hold
/// the writing end for as long as the bottle runs.
fn read_line(fd: &OwnedFd) -> String {
    let mut f = unsafe { fs::File::from_raw_fd(libc::dup(fd.as_raw_fd())) };
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while let Ok(1) = f.read(&mut b) {
        if b[0] == b'\n' {
            break;
        }
        line.push(b[0]);
    }
    String::from_utf8_lossy(&line).into_owned()
}

fn wait(pid: i32) -> i32 {
    let mut st = 0;
    loop {
        let r = unsafe { libc::waitpid(pid, &mut st, 0) };
        if r == pid {
            break;
        }
        if r < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return 1;
        }
    }
    if libc::WIFEXITED(st) { libc::WEXITSTATUS(st) } else { 128 + libc::WTERMSIG(st) }
}

/// What a bottle's start does to its prefix before the program runs,
/// decided outside the sandbox (where the layer's own files can be told
/// from the lower prefix's) and done inside it.
pub struct Upkeep {
    /// Bringing the prefix up to date for this Wine build (refresh.rs).
    refresh: crate::refresh::Decision,
    identity: String,
    /// The person's theme, for programs that follow Windows' (theme.rs).
    theme: crate::theme::Theme,
}

fn upkeep(plan: &Plan) -> Upkeep {
    use crate::refresh;
    let identity = refresh::identity();
    // The VM tests' way to start a bottle as before the refresh existed.
    let skip = std::env::var_os("TRANSOM_BOTTLE_NO_REFRESH").is_some();
    let decision = match &plan.source {
        _ if skip => refresh::Decision::default(),
        Source::Direct(folder) => {
            let pfx = crate::prefix::prefix(folder);
            refresh::decide_direct(&identity, pfx.join("drive_c").is_dir(), refresh::read_stamp(&pfx).as_deref())
        }
        Source::Layered { lower, layer } => {
            let upper = crate::prefix::prefix(&layer.join("upper"));
            let stamp = refresh::read_stamp(&upper);
            let l = refresh::Layer { stamp: stamp.as_deref(), own_files: refresh::layer_has_own_files(&upper) };
            refresh::decide_layered(&identity, refresh::read_stamp(&crate::prefix::prefix(lower)).as_deref(), &l)
        }
    };
    Upkeep { refresh: decision, identity, theme: crate::theme::Theme::of(&plan.home, if plan.game { 100 } else { crate::theme::screen_scale() }) }
}

fn start(plan: &Plan, rt: &Path, lock: fs::File, upkeep: &Upkeep) -> Result<i32, String> {
    let log = fs::File::create(&plan.log).map_err(|e| format!("{}: {e}", plan.log.display()))?;
    // Held by the bottle's processes only: when the last of them ends, so
    // does the proxy.
    let bus_hold = relays(plan, rt, &log);
    let (status_r, status_w) = pipe()?;
    let (pid_r, pid_w) = pipe()?;
    let rt_fd = sys::open_path(&rt.to_string_lossy())?;
    let pid_file = format!("{}.pid", plan.id);
    // The init's own hold on the start lock (another open of the file, so
    // it locks apart from this one): taken when it ends (init).
    let ending = fs::File::open(rt.join(format!("{}.lock", plan.id))).map_err(|e| e.to_string())?;
    let ending = Ending { lock: ending, rt: rt_fd.try_clone().map_err(|e| e.to_string())?, pid_file: pid_file.clone() };
    match unsafe { libc::fork() } {
        -1 => Err(std::io::Error::last_os_error().to_string()),
        0 => {
            // The start lock is the parent's to let go of once the bottle is
            // up. A copy here (and in the bottle's init, forked from this)
            // held it for the bottle's whole life, so a second program in a
            // running bottle waited for the first to end (qupid beside a
            // Quill run, on the Dell M4700).
            drop(lock);
            drop(status_r);
            drop(pid_r);
            let code = match outer(plan, upkeep, &log, &status_w, &ending) {
                Ok(init) => {
                    write_msg(&pid_w, &format!("{init}\n"));
                    drop(pid_w);
                    let code = wait(init);
                    let name = sys::cstr(&pid_file);
                    unsafe { libc::unlinkat(rt_fd.as_raw_fd(), name.as_ptr(), 0) };
                    code
                }
                Err(e) => {
                    write_msg(&status_w, &format!("error {e}\n"));
                    1
                }
            };
            unsafe { libc::_exit(code) }
        }
        child => {
            drop(bus_hold);
            drop(status_w);
            drop(pid_w);
            drop(ending);
            let init = read_line(&pid_r);
            if let Ok(init) = init.trim().parse::<i32>() {
                let _ = fs::write(rt.join(&pid_file), format!("{init}\n"));
            }
            drop(lock);
            // The bottle's init says when the program ends (or why it couldn't
            // start); the sandbox may outlast it.
            let msg = read_line(&status_r);
            if let Some(e) = msg.strip_prefix("error ") {
                wait(child);
                return Err(e.to_string());
            }
            match msg.strip_prefix("exit ").and_then(|c| c.trim().parse().ok()) {
                Some(code) => Ok(code),
                None => {
                    let code = wait(child);
                    Err(format!("the bottle ended unexpectedly (status {code})"))
                }
            }
        }
    }
}

const DBUS_PROXY: &str = "/usr/bin/xdg-dbus-proxy";
const SYSTEM_BUS: &str = "/run/dbus/system_bus_socket";

/// The filtered system bus's socket for a bottle (outside it).
fn bus_socket(plan: &Plan, rt: &Path) -> PathBuf {
    rt.join(format!("{}.system-bus", plan.id))
}

const CUPS_SOCKET: &str = "/run/cups/cups.sock";

/// The bottle's printing socket (outside it): a relay to CUPS's.
fn cups_socket(plan: &Plan, rt: &Path) -> PathBuf {
    rt.join(format!("{}.cups", plan.id))
}

/// Programs in a bottle are root in its user namespace, which two services
/// outside take them for: relays (one process outside the bottle, ending
/// with it) say who they really are.
///
/// - Printing: CUPS asks for the printing program's own account for Print
///   to PDF (PeerCred). CUPS's library in the bottle offers itself as root
///   (its uid there), which CUPS would refuse from this person's socket;
///   the relay names the person instead. Every bottle has it.
/// - Network scanners (sane-airscan, reached through Wine's TWAIN bridge)
///   are found with Avahi, which programs ask over the system's D-Bus. A
///   bottle with the network gets a copy of the system bus that carries
///   Avahi and nothing else (xdg-dbus-proxy, as Flatpak uses it), and the
///   relay signs programs in to it as the person rather than as uid 0.
///
/// Returns the lifeline: the relays and the proxy end when every copy of
/// it is closed.
fn relays(plan: &Plan, rt: &Path, log: &fs::File) -> Option<OwnedFd> {
    let (hold, line) = pipe().ok()?;
    let name = transom_config::user_name(plan.uid);
    let cups_at = cups_socket(plan, rt);
    let _ = fs::remove_file(&cups_at);
    let cups = Path::new(CUPS_SOCKET).exists().then(|| std::os::unix::net::UnixListener::bind(&cups_at).ok()).flatten();
    let bus = system_bus_proxy(plan, rt, log, &line);
    if cups.is_none() && bus.is_none() {
        return None;
    }
    match unsafe { libc::fork() } {
        -1 => return None,
        0 => {
            drop(hold);
            // Nothing else of this process's: above all not the bottle's
            // start lock, which a copy here would hold for good.
            let mut keep = vec![line.as_raw_fd(), 2];
            keep.extend(cups.iter().map(|l| l.as_raw_fd()));
            keep.extend(bus.iter().map(|(l, _)| l.as_raw_fd()));
            if let Ok(rd) = fs::read_dir("/proc/self/fd") {
                let fds: Vec<i32> = rd.flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.parse().ok())).collect();
                for fd in fds.into_iter().filter(|fd| !keep.contains(fd)) {
                    unsafe { libc::close(fd) };
                }
            }
            run_relays(cups, bus, plan.uid, name, line);
            unsafe { libc::_exit(0) }
        }
        _ => {}
    }
    drop(line);
    Some(hold)
}

/// Starts xdg-dbus-proxy (ending with `line`) and returns the listener the
/// bottle's programs reach it through, and where the proxy listens.
fn system_bus_proxy(plan: &Plan, rt: &Path, log: &fs::File, line: &OwnedFd) -> Option<(std::os::unix::net::UnixListener, PathBuf)> {
    if !plan.permissions.network || !Path::new(DBUS_PROXY).exists() || !Path::new(SYSTEM_BUS).exists() {
        return None;
    }
    let socket = bus_socket(plan, rt);
    let filtered = socket.with_extension("system-bus-filtered");
    let _ = fs::remove_file(&socket);
    let _ = fs::remove_file(&filtered);
    let line_fd = line.as_raw_fd();
    let mut cmd = Command::new(DBUS_PROXY);
    cmd.arg("--fd=3").arg(format!("unix:path={SYSTEM_BUS}")).arg(&filtered).args(["--filter", "--talk=org.freedesktop.Avahi"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(log.try_clone().ok().map_or(Stdio::null(), Stdio::from));
    unsafe {
        cmd.pre_exec(move || {
            // The lifeline as descriptor 3, kept across exec (the byte it
            // writes there when ready stays unread: its socket says so).
            if line_fd == 3 {
                libc::fcntl(3, libc::F_SETFD, 0);
            } else if libc::dup2(line_fd, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(&*log, "transom-bottle: no system bus for Avahi (network scanners): {e}");
            return None;
        }
    };
    // Reaped by whoever outlives it (this process, or init's subreaper).
    std::mem::forget(child);
    // Listening once its socket is there.
    let until = Instant::now() + Duration::from_secs(5);
    while !filtered.exists() {
        if Instant::now() > until {
            let _ = writeln!(&*log, "transom-bottle: the system bus proxy (for network scanners) didn't start");
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let listener = std::os::unix::net::UnixListener::bind(&socket).ok()?;
    Some((listener, filtered))
}

/// The relays' work, until the lifeline ends.
fn run_relays(cups: Option<std::os::unix::net::UnixListener>, bus: Option<(std::os::unix::net::UnixListener, PathBuf)>, uid: u32, name: String, line: OwnedFd) {
    if let Some(listener) = cups {
        let name = name.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let name = name.clone();
                std::thread::spawn(move || relay(client, Path::new(CUPS_SOCKET), |first| first, move |chunk, carry| peercred_as(chunk, carry, &name)));
            }
        });
    }
    if let Some((listener, upstream)) = bus {
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let upstream = upstream.clone();
                std::thread::spawn(move || relay(client, &upstream, move |first| auth_as(&first, uid), |chunk, _| chunk.to_vec()));
            }
        });
    }
    // The bottle's last process has gone when the pipe's other ends close.
    let mut pfd = libc::pollfd { fd: line.as_raw_fd(), events: 0, revents: 0 };
    loop {
        if unsafe { libc::poll(&mut pfd, 1, -1) } == 1 && pfd.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
            return;
        }
    }
}

/// One connection from the bottle to `upstream`: its first line (up to a
/// line end) passed through `first`, the rest through `rest` (which may
/// hold back a few bytes between reads in its carry); answers unchanged.
fn relay(client: std::os::unix::net::UnixStream, upstream: &Path, first: impl FnOnce(Vec<u8>) -> Vec<u8>, mut rest: impl FnMut(&[u8], &mut Vec<u8>) -> Vec<u8>) {
    let Ok(server) = std::os::unix::net::UnixStream::connect(upstream) else { return };
    let (Ok(c2), Ok(s2)) = (client.try_clone(), server.try_clone()) else { return };
    let back = std::thread::spawn(move || {
        let _ = std::io::copy(&mut &s2, &mut &c2);
        let _ = c2.shutdown(std::net::Shutdown::Both);
    });
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while line.len() < 512 && !line.ends_with(b"\r\n") {
        match (&client).read(&mut b) {
            Ok(1) => line.push(b[0]),
            _ => break,
        }
    }
    let mut carry = Vec::new();
    let mut out = rest(&first(line), &mut carry);
    let mut buf = [0u8; 16384];
    loop {
        if (&server).write_all(&out).is_err() {
            break;
        }
        match (&client).read(&mut buf) {
            Ok(0) | Err(_) => {
                let _ = (&server).write_all(&carry);
                break;
            }
            Ok(n) => out = rest(&buf[..n], &mut carry),
        }
    }
    let _ = server.shutdown(std::net::Shutdown::Both);
    let _ = back.join();
}

/// CUPS's library in a bottle offers "PeerCred root" (its uid there);
/// the person's own name goes instead. Bytes that could be the start of
/// that text wait in `carry` for the next read.
fn peercred_as(chunk: &[u8], carry: &mut Vec<u8>, name: &str) -> Vec<u8> {
    const ROOT: &[u8] = b"PeerCred root";
    let mut data = std::mem::take(carry);
    data.extend_from_slice(chunk);
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut i = 0;
    while i < data.len() {
        if data[i..].starts_with(ROOT) {
            out.extend_from_slice(format!("PeerCred {name}").as_bytes());
            i += ROOT.len();
        } else if ROOT.starts_with(&data[i..]) {
            // An unfinished match at the end: kept for the next read.
            carry.extend_from_slice(&data[i..]);
            break;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// A client's first D-Bus line with its EXTERNAL identity replaced by
/// `uid` (hex of its digits, as the protocol writes it); others unchanged.
fn auth_as(first: &[u8], uid: u32) -> Vec<u8> {
    let (nul, rest) = if first.first() == Some(&0) { (&first[..1], &first[1..]) } else { (&first[..0], first) };
    if !rest.starts_with(b"AUTH EXTERNAL") {
        return first.to_vec();
    }
    let hex: String = uid.to_string().bytes().map(|d| format!("{d:02x}")).collect();
    let mut out = nul.to_vec();
    out.extend_from_slice(format!("AUTH EXTERNAL {hex}\r\n").as_bytes());
    out
}

/// USB scanners SANE has a driver for (its udev rules mark them
/// libsane_matched): their device nodes, /dev/bus/usb/BBB/DDD.
fn scanner_nodes() -> Vec<String> {
    let Ok(rd) = fs::read_dir("/run/udev/data") else { return Vec::new() };
    let mut v: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let minor: u32 = name.strip_prefix("c189:")?.parse().ok()?;
            let text = fs::read_to_string(e.path()).ok()?;
            scanner_node(minor, &text)
        })
        .collect();
    v.sort();
    v
}

/// A USB device's node from its udev record (major 189), if it is a
/// scanner SANE matched.
fn scanner_node(minor: u32, udev: &str) -> Option<String> {
    udev.lines().any(|l| l == "E:libsane_matched=yes").then(|| format!("/dev/bus/usb/{:03}/{:03}", minor / 128 + 1, minor % 128 + 1))
}

/// In the first forked process: makes the namespaces and starts the
/// bottle's init in them. Returns the init's process number.
fn outer(plan: &Plan, upkeep: &Upkeep, log: &fs::File, status: &OwnedFd, ending: &Ending) -> Result<i32, String> {
    let mut flags = libc::CLONE_NEWUSER | libc::CLONE_NEWNS;
    if !plan.permissions.network {
        flags |= libc::CLONE_NEWNET;
    }
    sys::unshare(flags)?;
    sys::map_self(plan.uid, plan.gid)?;
    sys::unshare(libc::CLONE_NEWPID)?;
    match unsafe { libc::fork() } {
        -1 => Err(std::io::Error::last_os_error().to_string()),
        0 => {
            let code = match init(plan, upkeep, log, status, ending) {
                Ok(code) => code,
                Err(e) => {
                    write_msg(status, &format!("error {e}\n"));
                    1
                }
            };
            unsafe { libc::_exit(code) }
        }
        pid => Ok(pid),
    }
}

/// Devices every bottle gets.
const DEVICES: &[&str] = &["null", "zero", "full", "random", "urandom", "tty", "ntsync"];

/// Whether a device is a security key (FIDO/U2F): udev tags those, and the
/// person's own keys aren't a game controller for programs to talk to.
fn security_key(dev: &Path) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let Ok(m) = fs::metadata(dev) else { return false };
    if !m.file_type().is_char_device() {
        return false;
    }
    let rdev = m.rdev();
    let (major, minor) = (libc::major(rdev), libc::minor(rdev));
    fs::read_to_string(format!("/run/udev/data/c{major}:{minor}")).is_ok_and(|d| d.lines().any(|l| l == "E:ID_SECURITY_TOKEN=1" || l == "G:security-device" || l == "Q:security-device"))
}

/// The bottle's init: builds the sandbox, starts the program, and lasts
/// while anything runs in the bottle.
/// How a bottle's init ends safely: with the start lock held (a program
/// joining holds it until it is inside), its pid file removed so no other
/// joins, and the lock kept until it and its layer are gone, so the next
/// program starts a new bottle rather than joining one that is ending
/// (win-graphics: a program started as the last one ended was killed with
/// the bottle, status 137).
pub struct Ending {
    lock: fs::File,
    rt: OwnedFd,
    pid_file: String,
}

impl Ending {
    /// Taken (true) if no program is joining; the pid file then goes.
    fn take(&self, fuse: Option<i32>) -> bool {
        if unsafe { libc::flock(self.lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return false;
        }
        if others(fuse) > 0 {
            unsafe { libc::flock(self.lock.as_raw_fd(), libc::LOCK_UN) };
            return false;
        }
        let name = sys::cstr(&self.pid_file);
        unsafe { libc::unlinkat(self.rt.as_raw_fd(), name.as_ptr(), 0) };
        true
    }
}

fn init(plan: &Plan, upkeep: &Upkeep, log: &fs::File, status: &OwnedFd, ending: &Ending) -> Result<i32, String> {
    unsafe { libc::prctl(libc::PR_SET_NAME, c"transom-bottle".as_ptr()) };
    let fuse = build(plan, log)?;
    // Wine isn't running in the bottle yet: its prefix as this bottle sees
    // it (the person's layer over the lower one) is brought up to date for
    // this Wine build by Wine's own start-up.
    let pfx = crate::prefix::prefix(&inside(&plan.id));
    // The folders Wine's update makes in the profile, as they are before it.
    let made_before = upkeep.refresh.refresh.then(|| crate::prefix::update_folders(&pfx));
    if upkeep.refresh.refresh {
        let _ = writeln!(&*log, "transom-bottle: Wine has changed since this bottle last ran ({}): its Windows folder is brought up to date first", upkeep.identity);
    }
    if let Err(e) = crate::refresh::apply(&pfx, upkeep.refresh, &upkeep.identity) {
        let _ = writeln!(&*log, "transom-bottle: {e}");
    }
    // The person's light or dark theme and accent, where Windows keeps
    // them; and where Wine Mono is.
    let mut values = crate::theme::values(&upkeep.theme);
    values.extend(crate::prefix::mono_values());
    if let Err(e) = crate::prefix::set_user_values(&pfx, &values) {
        let _ = writeln!(&*log, "transom-bottle: the registry: {e}");
    }
    if let Err(e) = crate::prefix::set_user_colours(&pfx, crate::theme::high_contrast_colours(&upkeep.theme).as_deref()) {
        let _ = writeln!(&*log, "transom-bottle: the registry: {e}");
    }
    crate::prefix::fix_up(plan);
    sys::drop_privileges()?;
    let main = spawn(plan, log)?;
    // Reap everything; end once only the overlay is left.
    let mut main_status = None;
    loop {
        let mut st = 0;
        loop {
            let r = unsafe { libc::waitpid(-1, &mut st, libc::WNOHANG) };
            if r <= 0 {
                break;
            }
            if r == main {
                let code = if libc::WIFEXITED(st) { libc::WEXITSTATUS(st) } else { 128 + libc::WTERMSIG(st) };
                main_status = Some(code);
                write_msg(status, &format!("exit {code}\n"));
            }
            if Some(r) == fuse {
                // The layer went away under the program.
                write_msg(status, "error the bottle's layer stopped\n");
                return Ok(1);
            }
        }
        if main_status.is_some() && others(fuse) == 0 && ending.take(fuse) {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    // Files Wine's update added to C:\windows, linked to the system's
    // copies as in a new prefix (nothing runs in the bottle now).
    if upkeep.refresh.refresh {
        crate::prefix::relink_windows(&pfx);
    }
    // And the empty folders it made in the profile's own Documents and
    // Pictures (where they aren't the person's), as finish_new empties
    // them in a new prefix.
    if let Some(before) = &made_before {
        crate::prefix::remove_update_folders(&pfx, before);
    }
    if let Some(f) = fuse {
        unsafe { libc::kill(f, libc::SIGINT) };
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && unsafe { libc::waitpid(f, std::ptr::null_mut(), libc::WNOHANG) } == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(main_status.unwrap_or(0))
}

/// Processes in the bottle other than its init and the overlay.
fn others(fuse: Option<i32>) -> usize {
    let Ok(rd) = fs::read_dir("/proc") else { return 0 };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()))
        .filter(|&p| p != 1 && Some(p) != fuse)
        .count()
}

/// A path as /proc/self/mountinfo writes it: spaces, tabs, newlines and
/// backslashes as octal escapes (`\040`).
fn unescape(field: &str) -> String {
    let b = field.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let oct = b.get(i + 1..i + 4).filter(|d| b[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        if let Some(d) = oct {
            out.push(d.iter().fold(0u8, |v, c| v.wrapping_mul(8) + (c - b'0')));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mkdir(p: &str, mode: u32) -> Result<(), String> {
    fs::create_dir_all(p).map_err(|e| format!("{p}: {e}"))?;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode));
    Ok(())
}

/// Builds the sandbox's view of the system. Returns the overlay's process
/// number for an installed bottle.
fn build(plan: &Plan, log: &fs::File) -> Result<Option<i32>, String> {
    // Our mounts stay ours; drives plugged in later still appear.
    sys::mount("", "/", "", libc::MS_REC | libc::MS_SLAVE, None)?;
    let home = plan.home.to_string_lossy().into_owned();
    let user_dir = |f: Folder| plan.home.join(f.dir()).to_string_lossy().into_owned();
    let bottle = inside(&plan.id).to_string_lossy().into_owned();
    let opt = |p: &str| sys::open_path(p).ok();

    // Everything to be shown again, held before it's covered up.
    let x11 = opt("/tmp/.X11-unix");
    let (lower_fd, layer_fd, direct_fd) = match &plan.source {
        Source::Layered { lower, layer } => (Some(sys::open_path(&lower.to_string_lossy())?), Some(sys::open_path(&layer.to_string_lossy())?), None),
        Source::Direct(d) => (None, None, Some(sys::open_path(&d.to_string_lossy())?)),
    };
    let whole_home = plan.permissions.folders.contains(&Folder::Home) && !plan.scratch_folders;
    let home_fd = if whole_home { Some(sys::open_path(&home)?) } else { None };
    let folders: Vec<(Folder, Option<OwnedFd>)> =
        Folder::STANDARD.iter().map(|&f| (f, if !whole_home && !plan.scratch_folders && plan.permissions.folders.contains(&f) { opt(&user_dir(f)) } else { None })).collect();
    let read_only: Vec<(String, OwnedFd)> = plan.read_only.iter().filter_map(|p| opt(&p.to_string_lossy()).map(|fd| (p.to_string_lossy().into_owned(), fd))).collect();
    let writable: Vec<(String, OwnedFd)> = plan.writable.iter().filter_map(|p| opt(&p.to_string_lossy()).map(|fd| (p.to_string_lossy().into_owned(), fd))).collect();
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", plan.uid));
    // Sockets as (where they are, where the program finds them). Sound:
    // the PulseAudio-compatible server's socket for bottles (pipewire-pulse
    // listens there for them, recipes/pipewire), where programs look for
    // the usual one. Its connections see only sound devices and streams
    // (WirePlumber's "bottle" access, recipes/wireplumber) and can't load
    // sound-server modules. PipeWire's own socket isn't given: every
    // node is visible through it (cameras, a shared screen's stream).
    let mut sockets: Vec<(String, String)> = vec![(format!("{runtime}/{PULSE_BOTTLE}"), format!("{runtime}/pulse/native"))];
    // CUPS's socket where programs look for it: the relay's (above), or
    // CUPS's own if there is none.
    let cups = opt(&cups_socket(plan, &runtime_dir(plan.uid)).to_string_lossy()).or_else(|| opt(CUPS_SOCKET));
    if let Ok(w) = std::env::var("WAYLAND_DISPLAY") {
        let s = format!("{runtime}/{w}");
        sockets.push((s.clone(), s));
    }
    if plan.permissions.network {
        sockets.push(("/run/avahi-daemon/socket".into(), "/run/avahi-daemon/socket".into()));
    }
    let sockets: Vec<(String, OwnedFd)> = sockets.into_iter().filter_map(|(from, to)| opt(&from).map(|fd| (to, fd))).collect();
    // The filtered system bus (Avahi only), where programs look for the system's.
    let bus = if plan.permissions.network { opt(&bus_socket(plan, &runtime_dir(plan.uid)).to_string_lossy()) } else { None };
    // The desktop shell's socket for web links is in a folder of its own.
    let links = format!("{runtime}/{}", transom_config::bottle::LINKS_DIR);
    // /run/transom/gpu: the NVIDIA driver's EGL and Vulkan files, which
    // /etc/glvnd and /etc/vulkan lead to while it is in use (nvidia.rs).
    let run_ro: Vec<(&str, OwnedFd)> = ["/run/transom/generated", "/run/udev", transom_config::nvidia::RUN, links.as_str()].into_iter().filter_map(|p| opt(p).map(|fd| (p, fd))).collect();
    // The files /etc's links lead to (machine-id, resolv.conf): the new /run
    // had neither, so /etc/machine-id was missing inside (programs and their
    // D-Bus libraries complained and a portable program never started, on
    // the Dell M4700), and names couldn't be looked up.
    // (Not those in a folder bound already: /etc/hostname leads into
    // /run/transom/generated, read-only here, so no mount point can be made.)
    let run_files: Vec<(String, OwnedFd)> = etc_link_targets()
        .into_iter()
        .filter(|p| !run_ro.iter().any(|(d, _)| Path::new(p).starts_with(d)))
        .filter_map(|p| opt(&p).map(|fd| (p, fd)))
        .collect();
    let mut devices: Vec<String> = DEVICES.iter().map(|d| format!("/dev/{d}")).collect();
    devices.push("/dev/fuse".into());
    // Scanners, as printers are always there (Wine's TWAIN bridge).
    devices.extend(scanner_nodes());
    // (Terminals: a devpts of the bottle's own below, not the system's,
    // where the person's other terminals are open to any program of theirs.)
    let mut device_dirs = vec!["/dev/dri".to_string()];
    if let Ok(rd) = fs::read_dir("/dev") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            // The NVIDIA driver's own device files, beside /dev/dri: its
            // OpenGL and Vulkan draw through them (not nvidia-uvm: CUDA's,
            // which Transom doesn't have).
            if n == "nvidiactl" || n == "nvidia-modeset" || n.strip_prefix("nvidia").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
                devices.push(format!("/dev/{n}"));
                continue;
            }
            let want = (plan.permissions.controllers && n.starts_with("hidraw") && !security_key(&e.path())) || (plan.permissions.webcam && (n.starts_with("video") || n.starts_with("media")));
            if want {
                devices.push(format!("/dev/{n}"));
            }
        }
    }
    if plan.permissions.controllers {
        device_dirs.push("/dev/input".into());
    }
    let devices: Vec<(String, OwnedFd)> = devices.into_iter().filter_map(|d| opt(&d).map(|fd| (d, fd))).collect();
    let device_dirs: Vec<(String, OwnedFd)> = device_dirs.into_iter().filter_map(|d| opt(&d).map(|fd| (d, fd))).collect();

    // A new /proc for the new process namespace.
    sys::mount("proc", "/proc", "proc", libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, None)?;

    // /tmp: the bottle's own, with the X server's sockets.
    sys::tmpfs("/tmp", 0o1777)?;
    if let Some(fd) = &x11 {
        mkdir("/tmp/.X11-unix", 0o1777)?;
        sys::bind_fd(fd, "/tmp/.X11-unix", false)?;
    }

    // /apps: only this bottle.
    let staging = "/tmp/.transom-bottle";
    if let (Some(l), Some(y)) = (&lower_fd, &layer_fd) {
        mkdir(&format!("{staging}/lower"), 0o700)?;
        mkdir(&format!("{staging}/layer"), 0o700)?;
        sys::bind_fd(l, &format!("{staging}/lower"), true)?;
        sys::bind_fd(y, &format!("{staging}/layer"), false)?;
    }
    sys::tmpfs("/apps", 0o755)?;
    mkdir(&bottle, 0o755)?;
    if let Some(d) = &direct_fd {
        sys::bind_fd(d, &bottle, false)?;
    }

    // /dev: new, with only what the bottle may use.
    sys::tmpfs("/dev", 0o755)?;
    for (d, fd) in &devices {
        sys::mount_point(d, fd)?;
        sys::bind_fd(fd, d, false)?;
    }
    for (d, fd) in &device_dirs {
        mkdir(d, 0o755)?;
        sys::bind_fd(fd, d, false)?;
    }
    mkdir("/dev/shm", 0o1777)?;
    sys::tmpfs("/dev/shm", 0o1777)?;
    mkdir("/dev/pts", 0o755)?;
    match sys::mount("devpts", "/dev/pts", "devpts", libc::MS_NOSUID | libc::MS_NOEXEC, Some("newinstance,ptmxmode=0666,mode=0620")) {
        Ok(()) => {
            let _ = std::os::unix::fs::symlink("pts/ptmx", "/dev/ptmx");
        }
        Err(e) => {
            let _ = writeln!(&*log, "transom-bottle: no terminals in the bottle: {e}");
        }
    }
    for (link, to) in [("/dev/fd", "/proc/self/fd"), ("/dev/stdin", "/proc/self/fd/0"), ("/dev/stdout", "/proc/self/fd/1"), ("/dev/stderr", "/proc/self/fd/2")] {
        let _ = std::os::unix::fs::symlink(to, link);
    }

    // The person's layer over the installed bottle.
    let fuse = if lower_fd.is_some() {
        let opts = format!("lowerdir={staging}/lower,upperdir={staging}/layer/upper,workdir={staging}/layer/work,squash_to_root");
        // Its messages go to the bottle's log.
        let err = log.try_clone().map_err(|e| e.to_string())?;
        let mut overlay = Command::new("/usr/bin/fuse-overlayfs");
        // It outlasts the program: signing out or shutting down sends TERM
        // to the whole bottle, and Wine still saves its registry and files
        // as it ends, which fails once the layer has gone. (libfuse leaves
        // an ignored signal ignored; the bottle's init ends it with INT.)
        unsafe {
            overlay.pre_exec(|| {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
                libc::signal(libc::SIGHUP, libc::SIG_IGN);
                Ok(())
            });
        }
        let mut child = overlay
            .args(["-f", "-o", &opts, &bottle])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(err)
            .spawn()
            .map_err(|e| format!("fuse-overlayfs: {e}"))?;
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            if mounts.lines().any(|l| l.split(' ').nth(4).map(unescape) == Some(bottle.clone()) && l.contains("fuse")) {
                break;
            }
            if let Ok(Some(st)) = child.try_wait() {
                return Err(format!("the bottle's layer couldn't be mounted ({st}); see {}", plan.log.display()));
            }
            if Instant::now() > until {
                let _ = child.kill();
                return Err("the bottle's layer took too long to mount".into());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let pid = child.id() as i32;
        std::mem::forget(child);
        // The overlay has what it needs open; the raw folders go.
        sys::detach(&format!("{staging}/lower"));
        sys::detach(&format!("{staging}/layer"));
        sys::detach("/dev/fuse");
        let _ = fs::remove_dir_all(staging);
        Some(pid)
    } else {
        None
    };
    crate::prefix::bind_programs(&plan.id)?;

    // /users: only the person's folders the bottle may see.
    sys::tmpfs("/users", 0o755)?;
    mkdir(&home, 0o700)?;
    if let Some(fd) = &home_fd {
        sys::bind_fd(fd, &home, false)?;
    } else {
        for (f, fd) in &folders {
            let d = user_dir(*f);
            mkdir(&d, 0o755)?;
            if let Some(fd) = fd {
                sys::bind_fd(fd, &d, false)?;
            }
        }
    }
    // Other drives only if allowed; the data disk, settings and the like never.
    if !plan.permissions.drives {
        let _ = sys::tmpfs("/volumes", 0o755);
    }
    for hidden in ["/data", "/config", "/mnt"] {
        let _ = sys::tmpfs(hidden, 0o755);
    }
    // Then the places it may read wherever they are (an installer's folder).
    for (p, fd) in &read_only {
        sys::mount_point(p, fd)?;
        sys::bind_fd(fd, p, true)?;
    }
    for (p, fd) in &writable {
        sys::mount_point(p, fd)?;
        sys::bind_fd(fd, p, false)?;
    }

    // /run: the sound, display and printing sockets, name resolution.
    sys::tmpfs("/run", 0o755)?;
    mkdir(&runtime, 0o700)?;
    for (s, fd) in &sockets {
        sys::mount_point(s, fd)?;
        sys::bind_fd(fd, s, false)?;
    }
    if let Some(fd) = &bus {
        sys::mount_point(SYSTEM_BUS, fd)?;
        sys::bind_fd(fd, SYSTEM_BUS, false)?;
    }
    if let Some(fd) = &cups {
        sys::mount_point(CUPS_SOCKET, fd)?;
        sys::bind_fd(fd, CUPS_SOCKET, false)?;
    }
    for (p, fd) in &run_ro {
        mkdir(p, 0o755)?;
        sys::bind_fd(fd, p, true)?;
    }
    for (p, fd) in &run_files {
        sys::mount_point(p, fd)?;
        sys::bind_fd(fd, p, true)?;
    }
    if !plan.permissions.network {
        sys::loopback_up();
    }
    Ok(fuse)
}

/// The files under /run that /etc's links lead to (/etc/machine-id ->
/// /run/transom/machine-id, /etc/resolv.conf -> /run/transom/resolv.conf).
fn etc_link_targets() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir("/etc") {
        for e in rd.flatten() {
            if let Ok(t) = fs::read_link(e.path()) {
                let t = t.to_string_lossy().into_owned();
                if t.starts_with("/run/") && Path::new(&t).is_file() {
                    v.push(t);
                }
            }
        }
    }
    v.sort();
    v
}

/// The places the program may reach at all (Landlock), as seen inside.
fn landlock_rules(plan: &Plan) -> Vec<(String, Access)> {
    let mut r: Vec<(String, Access)> = vec![
        ("/usr".into(), Access::Read),
        ("/etc".into(), Access::Read),
        ("/run".into(), Access::Read),
        ("/sys".into(), Access::Read),
        ("/proc".into(), Access::Write),
        ("/dev".into(), Access::Devices),
        ("/dev/shm".into(), Access::Write),
        ("/tmp".into(), Access::Write),
        (inside(&plan.id).to_string_lossy().into_owned(), Access::Write),
        (plan.home.to_string_lossy().into_owned(), Access::Write),
    ];
    if plan.permissions.drives {
        r.push(("/volumes".into(), Access::Write));
    }
    for p in &plan.read_only {
        r.push((p.to_string_lossy().into_owned(), Access::Read));
    }
    for p in &plan.writable {
        r.push((p.to_string_lossy().into_owned(), Access::Write));
    }
    r
}

/// Starts the program, locked down, as a child of the bottle's init.
fn spawn(plan: &Plan, log: &fs::File) -> Result<i32, String> {
    let rules = landlock_rules(plan);
    let mut cmd = command(plan, log)?;
    unsafe {
        cmd.pre_exec(move || {
            let r: Vec<(&str, Access)> = rules.iter().map(|(p, a)| (p.as_str(), *a)).collect();
            sys::landlock(&r, true).map_err(std::io::Error::other)?;
            sys::seccomp().map_err(std::io::Error::other)?;
            // Nothing transom-bottle was handed by whatever started it
            // goes on into the program (set to close when it starts).
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32 /* CLOSE_RANGE_CLOEXEC */);
            Ok(())
        });
    }
    let child = cmd.spawn().map_err(|e| format!("starting {} in {}: {e}", plan.argv[0], plan.cwd.display()))?;
    let pid = child.id() as i32;
    std::mem::forget(child);
    Ok(pid)
}

fn command(plan: &Plan, log: &fs::File) -> Result<Command, String> {
    let mut cmd = Command::new(&plan.argv[0]);
    cmd.args(&plan.argv[1..]).env_clear().envs(plan.env.iter().map(|(k, v)| (k, v))).current_dir(&plan.cwd).stdin(Stdio::null());
    if !plan.console {
        let out = log.try_clone().map_err(|e| e.to_string())?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        cmd.stdout(out).stderr(err);
    }
    Ok(cmd)
}

/// A later program in a bottle that's already running: into the same
/// namespaces, locked down the same way, sharing its Wine server.
fn join(plan: &Plan, init: i32, lock: fs::File) -> Result<i32, String> {
    let log = fs::OpenOptions::new().create(true).append(true).open(&plan.log).map_err(|e| format!("{}: {e}", plan.log.display()))?;
    match unsafe { libc::fork() } {
        -1 => Err(std::io::Error::last_os_error().to_string()),
        0 => {
            let code = (|| -> Result<i32, String> {
                // All opened first: once in the bottle's mounts, /proc is
                // the bottle's own, where the init has another number (the
                // process namespace's file wasn't found, so no second
                // program could join a running bottle).
                let ns = |n: &str| format!("/proc/{init}/ns/{n}");
                let kinds = [("user", libc::CLONE_NEWUSER), ("mnt", libc::CLONE_NEWNS), ("net", libc::CLONE_NEWNET), ("pid", libc::CLONE_NEWPID)];
                let mut files = Vec::new();
                // The bottle keeps the network it started with (a change
                // applies at its next start): its own namespace if it has one.
                let own_net = fs::read_link(ns("net")).ok() != fs::read_link("/proc/self/ns/net").ok();
                for (n, kind) in kinds {
                    if n == "net" && !own_net {
                        continue;
                    }
                    files.push((sys::open_ns(&ns(n))?, ns(n), kind));
                }
                for (f, path, kind) in &files {
                    sys::setns_file(f, path, *kind)?;
                }
                drop(files);
                std::env::set_current_dir("/").map_err(|e| e.to_string())?;
                // The process namespace applies to children only.
                match unsafe { libc::fork() } {
                    -1 => Err(std::io::Error::last_os_error().to_string()),
                    0 => {
                        let r = (|| -> Result<(), String> {
                            sys::drop_privileges()?;
                            let rules = landlock_rules(plan);
                            let r: Vec<(&str, Access)> = rules.iter().map(|(p, a)| (p.as_str(), *a)).collect();
                            sys::landlock(&r, true)?;
                            sys::seccomp()?;
                            let e = command(plan, &log)?.exec();
                            Err(format!("starting {}: {e}", plan.argv[0]))
                        })();
                        if let Err(e) = r {
                            eprintln!("transom-bottle: {e}");
                        }
                        unsafe { libc::_exit(127) }
                    }
                    pid => {
                        // Inside the bottle now (its init counts it): the
                        // lock goes, for everyone holding it.
                        unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN) };
                        Ok(wait(pid))
                    }
                }
            })();
            match code {
                Ok(c) => unsafe { libc::_exit(c) },
                Err(e) => {
                    eprintln!("transom-bottle: {e}");
                    unsafe { libc::_exit(1) }
                }
            }
        }
        pid => {
            // The child holds the lock until its program is inside.
            drop(lock);
            Ok(wait(pid))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{auth_as, peercred_as, scanner_node, unescape};

    #[test]
    fn printing_names_the_person() {
        let mut carry = Vec::new();
        assert_eq!(peercred_as(b"POST / HTTP/1.1\r\nAuthorization: PeerCred root\r\n\r\n", &mut carry, "live"), b"POST / HTTP/1.1\r\nAuthorization: PeerCred live\r\n\r\n");
        // Split between two reads.
        let a = peercred_as(b"Authorization: PeerCr", &mut carry, "live");
        let b = peercred_as(b"ed root\r\n", &mut carry, "live");
        assert_eq!([a, b].concat(), b"Authorization: PeerCred live\r\n");
        assert!(carry.is_empty());
        assert_eq!(peercred_as(b"Peer", &mut carry, "live"), b"");
        assert_eq!(carry, b"Peer");
    }

    #[test]
    fn bus_sign_in_names_the_person() {
        // "0" (root inside the bottle) becomes 1000, hex of its digits.
        assert_eq!(auth_as(b"\0AUTH EXTERNAL 30\r\n", 1000), b"\0AUTH EXTERNAL 31303030\r\n");
        assert_eq!(auth_as(b"\0AUTH EXTERNAL\r\n", 1000), b"\0AUTH EXTERNAL 31303030\r\n");
        assert_eq!(auth_as(b"\0AUTH ANONYMOUS\r\n", 1000), b"\0AUTH ANONYMOUS\r\n");
    }

    #[test]
    fn scanners_from_udev() {
        // Bus 1 device 4 is minor 3; bus 3 device 2 is minor 257.
        assert_eq!(scanner_node(3, "I:123\nE:ID_VENDOR=Canon\nE:libsane_matched=yes\nG:uaccess\n").as_deref(), Some("/dev/bus/usb/001/004"));
        assert_eq!(scanner_node(257, "E:libsane_matched=yes\n").as_deref(), Some("/dev/bus/usb/003/002"));
        assert_eq!(scanner_node(3, "E:ID_INPUT_MOUSE=1\n"), None);
    }

    #[test]
    fn mountinfo_paths() {
        assert_eq!(unescape("/apps/Transom\\040Test"), "/apps/Transom Test");
        assert_eq!(unescape("/a\\134b\\011c"), "/a\\b\tc");
        assert_eq!(unescape("/apps/Plain"), "/apps/Plain");
        assert_eq!(unescape("/x\\04"), "/x\\04");
    }
}
