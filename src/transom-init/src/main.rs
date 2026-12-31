//! transom-init: Transom's process 1.
//!
//! It mounts the basic filesystems, sets up the resource groups (cgroups),
//! starts the items in `[startup]` in order and keeps the services running by
//! their restart policy. Each service's output goes to its own log. At
//! shutdown it stops every service, unmounts the data disk and switches off or
//! restarts the PC.
//!
//! Signals: SIGINT (Ctrl-Alt-Del) and SIGTERM restart the PC; SIGUSR2 and
//! SIGPWR switch it off. The `transom` command talks to the control socket.

mod cgroup;
mod control;
mod logs;
mod sys;

use logs::Logs;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use transom_config::{BUILTINS, CGROUP_ROOT, Config, INIT_GROUP, Kind, Restart, Service};

pub const LOG_NAME: &str = "transom-init";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// A daemon started but not yet ready (its `ready` path doesn't exist yet).
    Starting,
    Running,
    /// A oneshot that finished successfully.
    Done,
    Failed,
    Stopping,
    Stopped,
    /// Waiting to be restarted after it ended.
    Restarting,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Starting => "starting",
            State::Running => "running",
            State::Done => "done",
            State::Failed => "failed",
            State::Stopping => "stopping",
            State::Stopped => "stopped",
            State::Restarting => "restarting",
        }
    }
}

pub struct Unit {
    pub name: String,
    pub svc: Service,
    pub tty: Option<String>,
    pub state: State,
    pub pid: Option<i32>,
    /// For a oneshot: which of its commands is running.
    step: usize,
    pub restarts: u32,
    started: Option<Instant>,
    pub since: SystemTime,
    backoff: Duration,
    restart_at: Option<Instant>,
    stop_deadline: Option<Instant>,
    out: Option<OwnedFd>,
    pub detail: String,
    cgroup: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Poweroff,
    Reboot,
}

struct Wait {
    units: Vec<String>,
    deadline: Instant,
    /// true: wait for the units to finish (oneshot); false: for `ready`.
    exit: bool,
}

pub struct Init {
    pub config: Config,
    pub units: Vec<Unit>,
    logs: Logs,
    queue: VecDeque<String>,
    done_items: HashSet<String>,
    /// Whether this start's slot has been marked good (once per start).
    slot_marked: bool,
    /// Startup items waiting for the device they need (see `needs`).
    pub waiting: Vec<String>,
    wait: Option<Wait>,
    shutdown: Option<(Action, Instant)>,
    data_mounted: bool,
}

/// Kernel settings applied at every start, before the network comes up
/// (docs/hardening.md says why each).
const HARDENING: &[(&str, &str)] = &[
    // Links and files in shared folders (/tmp) can't be used to trick a
    // program into writing where its owner didn't mean.
    ("fs.protected_symlinks", "1"),
    ("fs.protected_hardlinks", "1"),
    ("fs.protected_fifos", "1"),
    ("fs.protected_regular", "1"),
    // No booting another kernel from the running one (it would sidestep the
    // verified system image).
    ("kernel.kexec_load_disabled", "1"),
    // Kernel addresses hidden from programs that aren't root.
    ("kernel.kptr_restrict", "1"),
    ("net.core.bpf_jit_harden", "2"),
    // No line disciplines loaded for an unusual terminal on request.
    ("dev.tty.ldisc_autoload", "0"),
    // No core dumps: a crashing program leaves no "core" file behind.
    ("kernel.core_pattern", "|/usr/bin/false"),
    // A computer, not a router: no ICMP redirects taken or sent, and
    // replies only on the way they could have come (loose, so VPNs and
    // several connections still work).
    ("net.ipv4.conf.all.accept_redirects", "0"),
    ("net.ipv4.conf.default.accept_redirects", "0"),
    ("net.ipv4.conf.all.secure_redirects", "0"),
    ("net.ipv4.conf.default.secure_redirects", "0"),
    ("net.ipv6.conf.all.accept_redirects", "0"),
    ("net.ipv6.conf.default.accept_redirects", "0"),
    ("net.ipv4.conf.all.send_redirects", "0"),
    ("net.ipv4.conf.default.send_redirects", "0"),
    ("net.ipv4.conf.all.rp_filter", "2"),
    ("net.ipv4.conf.default.rp_filter", "2"),
    // Room for programs that map many areas of memory, as Arch and SteamOS
    // give them (Proton warns below this: "will prevent some games from
    // working"; R14, Star Trek Online's launcher).
    ("vm.max_map_count", "1048576"),
    // As SteamOS (R14, the comparison in docs/compatibility.md): no
    // slowing down a program that does split locks (some games do, and
    // stutter badly with it: the guard is against a program slowing the
    // computer on purpose), and more inotify instances (Steam, browser
    // launchers and Wine's file watching use many; 128 by default).
    ("kernel.split_lock_mitigate", "0"),
    ("fs.inotify.max_user_instances", "8192"),
];

/// Open files: 1024 by default, as Linux programs expect, and up to 524288
/// for those that ask (Steam and Proton raise their own; Wine's embedded
/// browsers and game launchers need thousands). As systemd sets it for
/// Arch. Set on process 1, so every service and session inherits it (the
/// kernel's own hard limit is 4096: Star Trek Online's launcher ran out,
/// "Too many open files", R14).
fn open_file_limits() {
    let l = libc::rlimit { rlim_cur: 1024, rlim_max: 524_288 };
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &l) };
}

fn main() {
    if std::process::id() != 1 {
        eprintln!("transom-init runs as process 1 when Transom starts. To manage services, use the 'transom' command.");
        std::process::exit(1);
    }
    std::panic::set_hook(Box::new(on_panic));
    unsafe { libc::umask(0o022) };
    let _ = std::env::set_current_dir("/");
    if let Err(e) = run() {
        // Nothing sensible is left to do; keep the console readable.
        sys::console(&format!("cannot continue: {e}"));
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
}

/// A bug: process 1 must not end (the kernel then panics, and its report
/// scrolls the message off the screen). The message goes to the kernel's
/// log at emergency level, which every console shows even with `quiet`
/// (CONSOLE_LOGLEVEL_QUIET=1), and everything stops with it on screen.
fn on_panic(info: &std::panic::PanicHookInfo) {
    use std::io::Write;
    let msg = format!("transom-init crashed: {info}").replace('\n', " ");
    // The note after it goes the same way: the kernel prints its log from
    // a thread of its own (7.x), so a note written to the console directly
    // came out above the message it points to.
    let stopped = "transom-init: the system is stopped. Please report the line above (a photo of the screen will do).";
    let logged = fs::OpenOptions::new()
        .write(true)
        .open("/dev/kmsg")
        .and_then(|mut k| k.write_all(format!("<0>{msg}\n").as_bytes()).and_then(|_| k.write_all(format!("<0>{stopped}\n").as_bytes())))
        .is_ok();
    if !logged {
        sys::console(&msg);
        sys::console("the system is stopped. Please report the line above (a photo of the screen will do).");
    }
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn early_mounts() -> Result<(), String> {
    let (nosuid, nodev, noexec) = (libc::MS_NOSUID, libc::MS_NODEV, libc::MS_NOEXEC);
    sys::ensure_mount("proc", "/proc", "proc", nosuid | nodev | noexec, None)?;
    sys::ensure_mount("sysfs", "/sys", "sysfs", nosuid | nodev | noexec, None)?;
    // The kernel's security state (lockdown, the security modules), readable
    // where tools expect it.
    let _ = sys::ensure_mount("securityfs", "/sys/kernel/security", "securityfs", nosuid | nodev | noexec, None);
    // The firmware's variables (boot entries), on a PC started the UEFI way.
    if Path::new("/sys/firmware/efi/efivars").exists() {
        let _ = sys::ensure_mount("efivarfs", "/sys/firmware/efi/efivars", "efivarfs", nosuid | nodev | noexec, None);
    }
    sys::ensure_mount("devtmpfs", "/dev", "devtmpfs", nosuid, Some("mode=0755"))?;
    sys::ensure_mount("tmpfs", "/run", "tmpfs", nosuid | nodev, Some("mode=0755"))?;
    sys::ensure_mount("devpts", "/dev/pts", "devpts", nosuid | noexec, Some("gid=5,mode=620,ptmxmode=000"))?;
    sys::ensure_mount("tmpfs", "/dev/shm", "tmpfs", nosuid | nodev, Some("mode=1777"))?;
    sys::ensure_mount("tmpfs", "/tmp", "tmpfs", nosuid | nodev, Some("mode=1777"))?;
    // Socket folders X11 programs and XWayland expect, shared by all users.
    for d in ["/tmp/.X11-unix", "/tmp/.ICE-unix"] {
        let _ = fs::create_dir_all(d);
        let _ = fs::set_permissions(d, std::os::unix::fs::PermissionsExt::from_mode(0o1777));
    }
    sys::ensure_mount("tmpfs", "/var", "tmpfs", nosuid | nodev, Some("mode=0755"))?;
    // root's home: writable, but only until shutdown (root can't sign in;
    // it is used by administrator shells).
    sys::ensure_mount("tmpfs", "/root", "tmpfs", nosuid | nodev, Some("mode=0700"))?;
    for d in ["/var/log", "/var/lib", "/var/cache", "/run/transom"] {
        let _ = fs::create_dir_all(d);
    }
    let _ = fs::create_dir_all("/var/tmp");
    // The traditional names some programs still use (iwd's D-Bus library
    // looks for /var/run/dbus).
    let _ = fs::create_dir_all("/run/lock");
    let _ = std::os::unix::fs::symlink("/run", "/var/run");
    let _ = std::os::unix::fs::symlink("/run/lock", "/var/lock");
    let _ = fs::set_permissions("/var/tmp", std::os::unix::fs::PermissionsExt::from_mode(0o1777));
    let _ = std::os::unix::fs::symlink("/proc/self/fd", "/dev/fd");
    cgroup::mount()
}

/// Device nodes for drivers that load when their node is first opened
/// (/dev/fuse, /dev/net/tun, /dev/uinput, /dev/snd/seq, /dev/loop-control
/// ...): the kernel lists them in modules.devname, and devtmpfs only has
/// nodes for drivers already loaded. Owned by root, mode 0600; udev sets
/// the real owner and mode once the driver is in.
fn static_nodes() {
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let Ok(list) = fs::read_to_string(format!("/usr/lib/modules/{}/modules.devname", release.trim())) else { return };
    for (name, kind, major, minor) in parse_devname(&list) {
        let path = Path::new("/dev").join(name);
        if path.exists() {
            continue;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mode = if kind == 'c' { libc::S_IFCHR } else { libc::S_IFBLK } | 0o600;
        let c = sys::cstr(&path.to_string_lossy());
        unsafe { libc::mknod(c.as_ptr(), mode, libc::makedev(major, minor)) };
    }
}

/// "uinput uinput c10:223" -> ("uinput", 'c', 10, 223); comments and
/// anything malformed are skipped, as are names reaching outside /dev.
fn parse_devname(list: &str) -> Vec<(&str, char, u32, u32)> {
    list.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (_module, name, dev) = (f.next()?, f.next()?, f.next()?);
            let kind = dev.chars().next().filter(|k| *k == 'c' || *k == 'b')?;
            let (major, minor) = dev[1..].split_once(':')?;
            if name.starts_with('/') || name.split('/').any(|p| p == "..") {
                return None;
            }
            Some((name, kind, major.parse().ok()?, minor.parse().ok()?))
        })
        .collect()
}

fn run() -> Result<(), String> {
    early_mounts()?;
    if fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.split_whitespace().any(|w| w == "transom.crashtest=init")) {
        panic!("a deliberate crash (transom.crashtest=init), to test that a crash's message stays on screen");
    }
    static_nodes();
    sys::disable_ctrl_alt_del();
    // Loopback (127.0.0.1) is needed by local programs before any network.
    if let Err(e) = sys::loopback_up() {
        sys::console(&format!("loopback: {e}"));
    }
    let sfd = sys::signalfd(&[libc::SIGCHLD, libc::SIGINT, libc::SIGTERM, libc::SIGUSR2, libc::SIGPWR, libc::SIGHUP])?;

    let loaded = Config::load(Path::new(transom_config::DEFAULTS), None).map_err(|e| format!("the built-in settings are broken: {e}"))?;
    let config = loaded.config;
    let mut logs = Logs::new(Path::new(logs::EARLY_DIR), config.system.log_size, config.system.log_keep);
    // The built-in accounts and groups, so device groups resolve from the start.
    if let Err(e) = write_accounts(false) {
        logs.line(LOG_NAME, &format!("accounts: {e}"));
    }
    logs.line(LOG_NAME, &format!("Transom is starting ({})", std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim()));
    if let Err(e) = sys::sethostname(&config.system.hostname) {
        logs.line(LOG_NAME, &e);
    }
    for w in cgroup::setup(&config.groups) {
        logs.line(LOG_NAME, &format!("resource groups: {w}"));
    }
    open_file_limits();
    // Hardening (roadmap step 16, docs/hardening.md): what a distribution's
    // own start-up (systemd's sysctl defaults) would otherwise set.
    for (key, value) in HARDENING {
        let path = format!("/proc/sys/{}", key.replace('.', "/"));
        if let Err(e) = fs::write(&path, value) {
            logs.line(LOG_NAME, &format!("hardening: {key} = {value} not set ({e})"));
        }
    }
    // The kernel's thrashing guard (MGLRU's min_ttl_ms): when the memory
    // used in the last quarter of a second can't be kept, the kernel ends a
    // process (the most willing first: Jalousie's background tab processes)
    // rather than the whole computer freezing while it reclaims and
    // re-reads. Not a whole second, as until 2026-12-19: while a program
    // loads fast nearly everything was used that recently, so programs that
    // would have fitted were ended (measured in docs/roadmap.md).
    if let Err(e) = fs::write("/sys/kernel/mm/lru_gen/min_ttl_ms", "250") {
        logs.line(LOG_NAME, &format!("memory: the thrashing guard isn't on ({e})"));
    }

    let _ = fs::remove_file(transom_config::CONTROL_SOCKET);
    let listener = UnixListener::bind(transom_config::CONTROL_SOCKET).map_err(|e| format!("control socket: {e}"))?;
    // Open to everyone for reading states; control.rs refuses changes from anyone but root.
    let _ = fs::set_permissions(transom_config::CONTROL_SOCKET, std::os::unix::fs::PermissionsExt::from_mode(0o666));
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let queue = config.startup.iter().map(|s| s.name.clone()).collect();
    let mut init = Init { config, units: Vec::new(), logs, queue, done_items: HashSet::new(),
            slot_marked: false, waiting: Vec::new(), wait: None, shutdown: None, data_mounted: false };
    init.event_loop(&sfd, &listener)
}

impl Init {
    pub fn log(&mut self, msg: &str) {
        self.logs.line(LOG_NAME, msg);
    }

    /// Logs and also shows on the console.
    pub fn warn(&mut self, msg: &str) {
        self.logs.line(LOG_NAME, msg);
        sys::console(msg);
    }

    fn event_loop(&mut self, sfd: &OwnedFd, listener: &UnixListener) -> Result<(), String> {
        loop {
            self.advance_startup();
            self.check_timers();
            if let Some((action, deadline)) = self.shutdown {
                if self.units.iter().all(|u| u.pid.is_none() && cgroup::is_empty(&u.cgroup)) || Instant::now() >= deadline {
                    self.finish_shutdown(action);
                }
            }

            let mut fds = vec![
                libc::pollfd { fd: sfd.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            let mut owners = Vec::new();
            for (i, u) in self.units.iter().enumerate() {
                if let Some(fd) = &u.out {
                    fds.push(libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 });
                    owners.push(i);
                }
            }
            let timeout = self.poll_timeout();
            let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
            if n < 0 {
                continue;
            }
            if fds[0].revents != 0 {
                for sig in sys::read_signals(sfd) {
                    match sig {
                        libc::SIGCHLD => self.reap_children(),
                        libc::SIGINT | libc::SIGTERM => self.begin_shutdown(Action::Reboot),
                        libc::SIGUSR2 | libc::SIGPWR => self.begin_shutdown(Action::Poweroff),
                        _ => {}
                    }
                }
            }
            for (k, &i) in owners.iter().enumerate() {
                let rev = fds[2 + k].revents;
                if rev != 0 {
                    self.read_output(i, rev);
                }
            }
            if fds[1].revents != 0 {
                while let Ok((stream, _)) = listener.accept() {
                    control::handle(self, stream);
                }
            }
        }
    }

    /// How long poll may sleep: until the next restart, stop deadline or
    /// startup check, or a minute when nothing is due.
    fn poll_timeout(&self) -> libc::c_int {
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        let mut consider = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for u in &self.units {
            consider(u.restart_at);
            consider(u.stop_deadline);
        }
        if let Some(w) = &self.wait {
            consider(Some(w.deadline));
            if !w.exit {
                consider(Some(now + Duration::from_millis(20)));
            }
        }
        if let Some((_, d)) = self.shutdown {
            consider(Some(d.min(now + Duration::from_millis(100))));
        }
        match next {
            Some(t) => t.saturating_duration_since(now).as_millis().min(60_000) as libc::c_int,
            None => 60_000,
        }
    }

    fn read_output(&mut self, i: usize, revents: libc::c_short) {
        let mut buf = [0u8; 65536];
        let Some(fd) = self.units[i].out.as_ref().map(|f| f.as_raw_fd()) else { return };
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        let name = self.units[i].name.clone();
        if n > 0 {
            self.logs.feed(&name, &buf[..n as usize]);
        } else if n == 0 || revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            self.logs.flush_partial(&name);
            self.units[i].out = None;
        }
    }

    // ---------------------------------------------------------------- startup

    fn advance_startup(&mut self) {
        if self.shutdown.is_some() {
            return;
        }
        while let Some(w) = self.wait.as_ref().map(|w| Wait { units: w.units.clone(), ..*w }) {
            let now = Instant::now();
            let finished = w.units.iter().all(|n| {
                self.units.iter().find(|u| &u.name == n).is_none_or(|u| {
                    if w.exit {
                        !matches!(u.state, State::Running | State::Starting)
                    } else {
                        u.state != State::Starting
                    }
                })
            });
            if finished {
                self.wait = None;
            } else if now >= w.deadline {
                let names = w.units.join(", ");
                let what = if w.exit { "to finish" } else { "to be ready" };
                self.warn(&format!("gave up waiting for {names} {what}; carrying on"));
                for n in w.units.clone() {
                    if let Some(u) = self.units.iter_mut().find(|u| u.name == n) {
                        if u.state == State::Starting {
                            u.state = State::Running;
                        }
                    }
                }
                self.wait = None;
            } else {
                return;
            }
        }
        while self.wait.is_none() {
            let Some(item) = self.queue.pop_front() else {
                self.startup_finished();
                return;
            };
            if !self.done_items.insert(item.clone()) {
                continue;
            }
            let Some(entry) = self.config.startup.iter().find(|s| s.name == item).cloned() else { continue };
            if !entry.enabled {
                self.log(&format!("startup: {item} is switched off ({}:{})", entry.file, entry.line));
                continue;
            }
            if BUILTINS.iter().any(|(b, _)| *b == item) {
                self.builtin(&item);
                continue;
            }
            let Some(svc) = self.config.service(&item).cloned() else { continue };
            if !svc.device_present() {
                self.log(&format!("startup: {item} waits for {} (it starts when the device appears)", svc.needs.as_deref().unwrap_or("")));
                self.waiting.push(item.clone());
                continue;
            }
            let names = self.start_service(&svc);
            let started: Vec<String> = names.into_iter().filter(|n| self.units.iter().any(|u| &u.name == n && u.pid.is_some())).collect();
            if started.is_empty() {
                continue;
            }
            match svc.kind {
                Kind::Oneshot => self.wait = Some(Wait { units: started, deadline: Instant::now() + svc.timeout, exit: true }),
                Kind::Daemon if svc.ready.is_some() => {
                    self.wait = Some(Wait { units: started, deadline: Instant::now() + svc.timeout, exit: false })
                }
                Kind::Daemon => {}
            }
        }
    }

    /// Every startup item has been started: an installed system that got
    /// this far marks its slot good, so GRUB keeps starting it (an update's
    /// trial is over; docs/updates.md).
    fn startup_finished(&mut self) {
        if self.slot_marked {
            return;
        }
        self.slot_marked = true;
        let changed = match transom_config::updates::mark_good() {
            Ok(Some(what)) => {
                self.log(&format!("updates: {what}"));
                true
            }
            Ok(None) => false,
            Err(e) => {
                self.warn(&format!("updates: couldn't mark this slot good: {e}"));
                return;
            }
        };
        // The EFI partition's shim and GRUB follow a slot that started
        // properly (docs/updates.md, Refreshing the EFI partition).
        for line in transom_config::esp::after_good_start(changed) {
            self.log(&format!("updates: {line}"));
        }
    }

    fn builtin(&mut self, item: &str) {
        if item == "drives" {
            self.mount_drives();
            self.reload_config();
        }
    }

    /// Checks the data disk (C:) before it is mounted, as Linux systems'
    /// `fsck -p` does at start: a clean one in a moment (only its summary is
    /// read); one the kernel marked as having errors, or one asked for with
    /// Check and repair (`tune2fs -E force_fsck`, which marks it), in full,
    /// with a progress bar on the screen. What the safe repairs (`-p`) can't
    /// fix is repaired as chkdsk /f would (`-y`). Until the fourth update
    /// nothing ever checked it (the Dell M4700).
    /// The data disk keeps 1% for the system, not ext4's 5%: on a 230 GB
    /// disk that was 11.5 GB nobody could use (the Dell M4700, 2026-12-31).
    /// The installer makes it so (`mkfs.ext4 -m 1`); a disk made before is
    /// changed once, here, before it is mounted.
    fn reserve_less(&mut self, dev: &str) {
        let Ok(info) = helper("/usr/bin/tune2fs", &["-l", dev]) else { return };
        let (Some(blocks), Some(reserved)) = (superblock_number(&info, "Block count:"), superblock_number(&info, "Reserved block count:")) else { return };
        if reserved * 200 <= blocks * 3 {
            return;
        }
        match helper("/usr/bin/tune2fs", &["-m", "1", dev]) {
            Ok(_) => self.log(&format!("drives: {dev} keeps 1% for the system now (was {}%)", reserved * 100 / blocks.max(1))),
            Err(e) => self.warn(&format!("drives: {dev}'s space kept for the system stays as it was ({e})")),
        }
    }

    fn check_data(&mut self, dev: &str) {
        let summary = helper("/usr/bin/dumpe2fs", &["-h", dev]).unwrap_or_default();
        let flagged = summary.lines().any(|l| l.starts_with("Filesystem state:") && l.contains("error"));
        // Still open from before: the last shutdown didn't close it (power
        // lost, or held off), and the check replays its journal.
        if summary.lines().any(|l| l.starts_with("Filesystem features:") && l.contains("needs_recovery")) {
            self.warn(&format!("drives: {dev} wasn't closed at the last shutdown (its journal is replayed)"));
        }
        if flagged {
            sys::console(&format!("checking the data disk (C:, {dev}) for errors; this can take a few minutes"));
        }
        // Check and repair at next restart (authd's file at the disk's top,
        // read without mounting it): a full check, repairing everything.
        let forced = helper("/usr/bin/debugfs", &["-R", "stat /check-at-start", dev]).is_ok_and(|t| t.contains("Inode:"));
        if forced {
            sys::console(&format!("checking and repairing the data disk (C:, {dev}), as asked; this can take a few minutes"));
            self.log(&format!("drives: {dev}: a full check was asked for"));
        }
        let code = if forced { on_console("/usr/bin/e2fsck", &["-f", "-y", "-C", "0", dev]) } else { on_console("/usr/bin/e2fsck", &["-p", "-C", "0", dev]) };
        let flagged = flagged || forced;
        let code = match code {
            Some(c) if c & 4 != 0 => {
                sys::console("the data disk has problems the quick repair can't fix safely: repairing it fully");
                self.warn(&format!("drives: e2fsck -p on {dev} left problems (status {c}); repairing with -y"));
                on_console("/usr/bin/e2fsck", &["-y", "-C", "0", dev])
            }
            c => c,
        };
        match code {
            Some(0) if flagged => self.log(&format!("drives: {dev} checked: no problems")),
            Some(0) => {}
            Some(c) if c & !3 == 0 => self.warn(&format!("drives: {dev} checked: problems found and repaired (status {c})")),
            Some(c) => self.warn(&format!("drives: {dev} checked: problems remain (status {c})")),
            None => self.warn(&format!("drives: {dev} couldn't be checked (e2fsck didn't run)")),
        }
    }

    /// The device with a file system (or encrypted volume) labelled `label`.
    /// On an installed system only one on the disk it starts from counts
    /// (its TRANSOM-SYSTEM partition's, mounted at /run/medium): a USB stick
    /// labelled like the data disk, present at start-up, isn't taken for it,
    /// with accounts and settings of its own (the maintainer, 2026-11-24). The
    /// live disc takes the first one, as a data disk can be any disk there.
    /// An encrypted volume shows twice once opened (early, by transom-boot):
    /// the partition (crypto_LUKS) and its opened mapping, with the same
    /// label. `opened_first` picks the mapping (swap is switched on there),
    /// else the partition (the data disk's unlocking starts from it).
    fn labelled(&mut self, label: &str, opened_first: bool) -> Option<String> {
        let found = helper("/usr/bin/blkid", &["-c", "/dev/null", "-o", "device", "-t", &format!("LABEL={label}")]).unwrap_or_default();
        let mut found: Vec<&str> = found.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        found.sort_by_key(|d| d.starts_with("/dev/mapper/") != opened_first);
        let Some(disk) = system_disk() else { return found.first().map(|d| d.to_string()) };
        let mine = found.iter().find(|d| disk_of(d).as_deref() == Some(disk.as_str())).map(|d| d.to_string());
        for other in found.iter().filter(|d| disk_of(d).as_deref() != Some(disk.as_str())) {
            self.warn(&format!("drives: {other} is labelled {label} but isn't on the disk Transom is installed on ({disk}): not used"));
        }
        mine
    }

    /// Mounts the data disk at /data and the settings folder at /config.
    fn mount_drives(&mut self) {
        let label = self.config.drives.data.clone();
        let mut device = None;
        if let Some(label) = &label {
            match self.labelled(label, false) {
                Some(dev) => device = Some(dev),
                None => self.log(&format!("drives: no disk labelled {label}; settings and logs are kept in memory until shutdown")),
            }
        }
        if let Some(dev) = device {
            let mut dev = dev;
            let mut fstype = helper("/usr/bin/blkid", &["-c", "/dev/null", "-o", "value", "-s", "TYPE", &dev]).unwrap_or_default();
            // An encrypted data partition (the installer's choice) is opened
            // with its passphrase, asked on the console (docs/updates.md),
            // unless transom-boot opened it already (with an encrypted swap).
            let opened_early = format!("/dev/mapper/{DATA_MAPPED}");
            if fstype == "crypto_LUKS" && Path::new(&opened_early).exists() {
                self.log(&format!("drives: {dev} was unlocked at start"));
                dev = opened_early;
                fstype = helper("/usr/bin/blkid", &["-c", "/dev/null", "-o", "value", "-s", "TYPE", &dev]).unwrap_or_default();
            } else if fstype == "crypto_LUKS" {
                match unlock_data(&dev) {
                    Ok(opened) => {
                        self.log(&format!("drives: {dev} unlocked as {opened}"));
                        fstype = helper("/usr/bin/blkid", &["-c", "/dev/null", "-o", "value", "-s", "TYPE", &opened]).unwrap_or_default();
                        dev = opened;
                    }
                    Err(e) => self.warn(&format!("drives: the encrypted data disk {dev} stays locked ({e}); settings and logs are kept in memory until shutdown")),
                }
            }
            let fstype = if fstype == "ntfs" { "ntfs3".to_string() } else { fstype };
            if matches!(fstype.as_str(), "ext2" | "ext3" | "ext4") {
                self.check_data(&dev);
                self.reserve_less(&dev);
            }
            match sys::mount(&dev, "/data", &fstype, libc::MS_NOSUID | libc::MS_NODEV, None) {
                Ok(()) => {
                    self.data_mounted = true;
                    self.log(&format!("drives: {dev} ({fstype}) mounted at /data"));
                    // The check it asked for is done (check_data).
                    let _ = fs::remove_file(CHECK_AT_START);
                }
                Err(e) => self.warn(&format!("drives: the data disk {dev} could not be mounted: {e}")),
            }
        }
        // The swap partition an installed system has (for hibernation and
        // memory pressure): on.
        if let Some(swap) = self.labelled("TRANSOM-SWAP", true) {
            if !swap.is_empty() {
                let c = sys::cstr(&swap);
                if unsafe { libc::swapon(c.as_ptr(), 0) } == 0 {
                    self.log(&format!("drives: swap on {swap}"));
                } else {
                    self.warn(&format!("drives: swap on {swap} couldn't be used: {}", std::io::Error::last_os_error()));
                }
            }
        }
        // Start over (R15): staged by Settings, or asked for from the boot
        // menu; before anything on the data disk is used.
        if self.data_mounted {
            self.start_over();
        }
        for (folder, mode) in [("config", 0o755), ("users", 0o755), ("apps", 0o755)] {
            let target = format!("/{folder}");
            if self.data_mounted {
                let src = format!("/data/{folder}");
                let _ = fs::create_dir_all(&src);
                let _ = fs::set_permissions(&src, std::os::unix::fs::PermissionsExt::from_mode(mode));
                if let Err(e) = sys::mount(&src, &target, "", libc::MS_BIND, None) {
                    self.warn(&format!("drives: {src} could not be used as {target}: {e}"));
                }
            } else if let Err(e) = sys::mount("tmpfs", &target, "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, Some(&format!("mode={mode:o}"))) {
                self.warn(&format!("drives: {target}: {e}"));
            }
        }
        // Flatpak apps installed for everyone (roadmap step 10) are in
        // /var/lib/flatpak, kept on the data disk (/var itself is in memory).
        let _ = fs::create_dir_all("/var/lib/flatpak");
        if self.data_mounted {
            let _ = fs::create_dir_all("/data/flatpak");
            if let Err(e) = sys::mount("/data/flatpak", "/var/lib/flatpak", "", libc::MS_BIND, None) {
                self.warn(&format!("drives: /data/flatpak could not be used for Flatpak: {e}"));
            }
        }
        if self.data_mounted {
            if let Err(e) = self.logs.move_to(Path::new("/data/logs")) {
                self.warn(&format!("drives: logs stay in memory: {e}"));
            }
        }
        match write_accounts(true) {
            Ok(Some(problem)) => {
                self.warn(&format!("accounts: {problem}"));
                self.warn("nobody can sign in until that file is fixed (the live account is not offered either)");
            }
            Ok(None) => {}
            Err(e) => self.warn(&format!("accounts: {e}")),
        }
        if self.data_mounted {
            for line in fix_service_groups() {
                self.log(&line);
            }
        }
    }

    /// Lays /config/system.ini over the defaults. The rest of the startup list
    /// follows the result; items already started keep the built-in settings.
    fn reload_config(&mut self) {
        match Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))) {
            Ok(loaded) => {
                for w in &loaded.warnings {
                    self.warn(&format!("ignoring {}: {w}", transom_config::OVERRIDES));
                    self.warn("using the built-in settings instead; fix the file and restart, or check it with 'transom config check'");
                }
                self.config = loaded.config;
            }
            Err(e) => self.warn(&format!("settings: {e}")),
        }
        self.logs.set_limits(self.config.system.log_size, self.config.system.log_keep);
        if let Err(e) = sys::sethostname(&self.config.system.hostname) {
            self.log(&e);
        }
        for w in cgroup::setup(&self.config.groups) {
            self.log(&format!("resource groups: {w}"));
        }
        self.queue = self.config.startup.iter().map(|s| s.name.clone()).filter(|n| !self.done_items.contains(n)).collect();
    }

    // --------------------------------------------------------------- services

    /// The ttys a service runs on: "console" means every active console, and
    /// tty2 too where tty1 is one.
    fn ttys_for(svc: &Service) -> Vec<Option<String>> {
        match svc.tty.as_deref() {
            None => vec![None],
            Some("console") => {
                let active = fs::read_to_string("/sys/class/tty/console/active").unwrap_or_default();
                let mut v: Vec<Option<String>> = Vec::new();
                for t in active.split_whitespace() {
                    let t = if t == "tty0" { "tty1" } else { t };
                    if sys::console_usable(t) && Path::new("/dev").join(t).exists() && !v.iter().any(|x| x.as_deref() == Some(t)) {
                        v.push(Some(t.to_string()));
                    }
                }
                if v.is_empty() {
                    v.push(Some("tty1".into()));
                }
                // A text sign-in on tty2 (Ctrl+Alt+F2) beside the desktop on
                // tty1: the way in when the desktop can't be used (the Dell
                // M4700's first update; the screen there was empty).
                if v.iter().any(|t| t.as_deref() == Some("tty1")) && Path::new("/dev/tty2").exists() {
                    v.push(Some("tty2".into()));
                }
                v
            }
            Some(t) => vec![Some(t.to_string())],
        }
    }

    /// Starts every copy of a service that isn't already running; returns the unit names.
    pub fn start_service(&mut self, svc: &Service) -> Vec<String> {
        let mut names = Vec::new();
        for tty in Self::ttys_for(svc) {
            let name = transom_config::unit_name(&svc.name, tty.as_deref());
            let i = match self.units.iter().position(|u| u.name == name) {
                Some(i) => {
                    self.units[i].svc = svc.clone();
                    i
                }
                None => {
                    self.units.push(Unit {
                        name: name.clone(),
                        svc: svc.clone(),
                        tty: tty.clone(),
                        state: State::Stopped,
                        pid: None,
                        step: 0,
                        restarts: 0,
                        started: None,
                        since: SystemTime::now(),
                        backoff: Duration::from_secs(1),
                        restart_at: None,
                        stop_deadline: None,
                        out: None,
                        detail: String::new(),
                        cgroup: cgroup::unit_dir(&svc.group, &name),
                    });
                    self.units.len() - 1
                }
            };
            if self.units[i].pid.is_none() {
                self.units[i].step = 0;
                self.units[i].restart_at = None;
                self.spawn(i);
            }
            names.push(name);
        }
        // Its parts (part_of) start with it.
        let parts: Vec<Service> = self.config.services.iter().filter(|p| p.part_of.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(&svc.name))).cloned().collect();
        for p in parts {
            names.extend(self.start_service(&p));
        }
        names
    }

    fn spawn(&mut self, i: usize) {
        let name = self.units[i].name.clone();
        let svc = self.units[i].svc.clone();
        let tty = self.units[i].tty.clone();
        let step = self.units[i].step;
        // A sandboxed service's places, its settings filled in.
        let mut places: Vec<(String, bool)> = svc.readable.iter().map(|p| (p, false)).chain(svc.writable.iter().map(|p| (p, true))).filter_map(|(p, w)| self.config.expand_path(p).map(|e| (e, w))).collect();
        add_etc_links(&mut places, Path::new("/etc"));
        match spawn_process(&svc, &name, tty.as_deref(), step, &places) {
            Ok((pid, out, dir, warnings)) => {
                for w in warnings {
                    self.log(&format!("{name}: {w}"));
                }
                let u = &mut self.units[i];
                u.pid = Some(pid);
                u.out = out;
                u.cgroup = dir;
                u.started = Some(Instant::now());
                u.since = SystemTime::now();
                u.state = if svc.kind == Kind::Daemon && svc.ready.is_some() { State::Starting } else { State::Running };
                u.detail.clear();
                let cmd = svc.exec[step].join(" ");
                self.log(&format!("started {name} (process {pid}): {cmd}"));
            }
            Err(e) => {
                self.warn(&format!("{name} could not be started: {e}"));
                self.units[i].detail = e;
                self.after_end(i, false);
            }
        }
    }

    fn reap_children(&mut self) {
        while let Some((pid, status)) = sys::reap() {
            let Some(i) = self.units.iter().position(|u| u.pid == Some(pid)) else { continue };
            let (ok, how) = sys::describe_status(status);
            let name = self.units[i].name.clone();
            self.units[i].pid = None;
            self.units[i].detail = how.clone();
            if self.units[i].state == State::Stopping {
                self.log(&format!("{name} stopped ({how})"));
                if cgroup::is_empty(&self.units[i].cgroup) {
                    self.units[i].state = State::Stopped;
                    self.units[i].stop_deadline = None;
                }
                continue;
            }
            let svc = self.units[i].svc.clone();
            if svc.kind == Kind::Oneshot && ok && self.units[i].step + 1 < svc.exec.len() {
                self.units[i].step += 1;
                self.spawn(i);
                continue;
            }
            self.log(&format!("{name} {how}"));
            self.after_end(i, ok);
        }
    }

    /// Decides what happens after a service's process ended by itself.
    fn after_end(&mut self, i: usize, ok: bool) {
        let svc = self.units[i].svc.clone();
        let name = self.units[i].name.clone();
        // A daemon's left-over children go with it.
        if !cgroup::is_empty(&self.units[i].cgroup) {
            cgroup::kill_all(&self.units[i].cgroup);
        }
        if svc.kind == Kind::Oneshot {
            self.units[i].state = if ok { State::Done } else { State::Failed };
            if !ok {
                let d = self.units[i].detail.clone();
                self.warn(&format!("{name} failed: {d}"));
            }
            return;
        }
        // The device it runs for has gone (the last USB printer unplugged):
        // it waits for the next one, as at start-up.
        if ok && svc.needs.is_some() && !svc.device_present() && self.shutdown.is_none() {
            self.units[i].state = State::Stopped;
            self.log(&format!("{name}: its device is gone; it starts again when one appears"));
            if !self.waiting.contains(&svc.name) {
                self.waiting.push(svc.name.clone());
            }
            return;
        }
        let restart = match svc.restart {
            Restart::Always => true,
            Restart::OnFailure => !ok,
            Restart::Never => false,
        };
        if !restart || self.shutdown.is_some() {
            self.units[i].state = if ok { State::Stopped } else { State::Failed };
            return;
        }
        let u = &mut self.units[i];
        let ran = u.started.map_or(Duration::ZERO, |s| s.elapsed());
        let delay = if ran >= Duration::from_secs(10) {
            u.backoff = Duration::from_secs(1);
            Duration::from_millis(100)
        } else {
            let d = u.backoff;
            u.backoff = (u.backoff * 2).min(Duration::from_secs(30));
            d
        };
        u.state = State::Restarting;
        u.restart_at = Some(Instant::now() + delay);
        u.restarts += 1;
        let n = u.restarts;
        self.log(&format!("{name} will be restarted in {} ms (restart {n})", delay.as_millis()));
    }

    fn check_timers(&mut self) {
        let now = Instant::now();
        for i in 0..self.units.len() {
            if self.units[i].restart_at.is_some_and(|t| now >= t) && self.shutdown.is_none() {
                self.units[i].restart_at = None;
                self.units[i].step = 0;
                self.spawn(i);
            }
            if self.units[i].stop_deadline.is_some_and(|t| now >= t) {
                self.units[i].stop_deadline = None;
                let name = self.units[i].name.clone();
                self.log(&format!("{name} did not stop in time; killing it"));
                cgroup::kill_all(&self.units[i].cgroup);
            }
            if self.units[i].state == State::Starting {
                if let Some(ready) = &self.units[i].svc.ready {
                    if Path::new(ready).exists() {
                        self.units[i].state = State::Running;
                        let name = self.units[i].name.clone();
                        self.log(&format!("{name} is ready"));
                    }
                }
            }
            if self.units[i].state == State::Stopping && self.units[i].pid.is_none() && cgroup::is_empty(&self.units[i].cgroup) {
                self.units[i].state = State::Stopped;
                self.units[i].stop_deadline = None;
            }
        }
    }

    /// Collects ended children now (used while a control request waits).
    pub fn reap_now(&mut self) {
        self.reap_children();
        for u in &mut self.units {
            if u.state == State::Stopping && u.pid.is_none() && cgroup::is_empty(&u.cgroup) {
                u.state = State::Stopped;
                u.stop_deadline = None;
            }
        }
    }

    /// Kills a unit that didn't stop in time and waits briefly for it to go.
    pub fn force_stop(&mut self, i: usize) {
        cgroup::kill_all(&self.units[i].cgroup);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && !(self.units[i].pid.is_none() && cgroup::is_empty(&self.units[i].cgroup)) {
            self.reap_children();
            std::thread::sleep(Duration::from_millis(20));
        }
        self.units[i].state = State::Stopped;
        self.units[i].stop_deadline = None;
    }

    /// Stops a unit: SIGTERM to all its processes, SIGKILL after stop_timeout.
    pub fn stop_unit(&mut self, i: usize) {
        let u = &mut self.units[i];
        u.restart_at = None;
        if u.pid.is_none() && cgroup::is_empty(&u.cgroup) {
            if matches!(u.state, State::Restarting | State::Starting | State::Running) {
                u.state = State::Stopped;
            }
            return;
        }
        u.state = State::Stopping;
        u.stop_deadline = Some(Instant::now() + u.svc.stop_timeout);
        // Programs on a terminal (interactive shells ignore TERM) expect HUP
        // when their terminal goes away.
        if u.tty.is_some() {
            if let Some(pid) = u.pid {
                sys::kill(pid, libc::SIGHUP);
            }
            cgroup::signal_all(&u.cgroup, libc::SIGHUP);
        }
        if let Some(pid) = u.pid {
            sys::kill(pid, libc::SIGTERM);
            sys::kill(pid, libc::SIGCONT);
        }
        cgroup::signal_all(&u.cgroup, libc::SIGTERM);
        let name = u.name.clone();
        self.log(&format!("stopping {name}"));
    }

    // --------------------------------------------------------------- shutdown

    pub fn begin_shutdown(&mut self, action: Action) {
        if self.shutdown.is_some() {
            return;
        }
        let what = if action == Action::Poweroff { "switching off" } else { "restarting" };
        self.warn(&format!("{what}: stopping services"));
        let longest = self.units.iter().map(|u| u.svc.stop_timeout).max().unwrap_or_default().min(Duration::from_secs(30));
        self.shutdown = Some((action, Instant::now() + longest + Duration::from_millis(500)));
        self.wait = None;
        self.queue.clear();
        for i in (0..self.units.len()).rev() {
            self.stop_unit(i);
        }
    }

    fn finish_shutdown(&mut self, action: Action) -> ! {
        for u in &self.units {
            cgroup::kill_all(&u.cgroup);
        }
        // Anything else still running (helpers, strays) gets TERM, then KILL.
        // Every process left is a child of process 1 by now (orphans are
        // re-parented here), so "no children" means everything has gone.
        sys::kill(-1, libc::SIGTERM);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && sys::has_children() {
            while sys::reap().is_some() {}
            std::thread::sleep(Duration::from_millis(20));
        }
        sys::kill(-1, libc::SIGKILL);
        // Killed processes take a moment to go (a big program's memory,
        // files being closed): unmounting at once failed as busy while they
        // still held files, so the disk wasn't closed after all.
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && sys::has_children() {
            while sys::reap().is_some() {}
            std::thread::sleep(Duration::from_millis(20));
        }
        while sys::reap().is_some() {}
        self.log("all processes stopped");
        self.logs.close_all();
        sys::sync();
        // Every mount of a disk, the latest first: the data disk is at /data,
        // /config, /users, /apps and /var/lib/flatpak, and other drives under
        // /volumes. Only /config and /data were let go of, so the disk was
        // never closed and each start replayed its journal (the Dell
        // M4700). What can't be unmounted is made read-only, which closes
        // the filesystem as cleanly.
        for m in sys::disk_mounts().iter().rev() {
            if sys::umount(m).is_err() {
                let _ = sys::remount_readonly(m);
            }
        }
        sys::sync();
        let (cmd, word) = match action {
            Action::Poweroff => (libc::RB_POWER_OFF, "switching off"),
            Action::Reboot => (libc::RB_AUTOBOOT, "restarting"),
        };
        sys::console(&format!("{word} now"));
        sys::reboot(cmd)
    }
}

/// Starts one command of a service in its cgroup, with its output going to a
/// pipe (for the log) or to its tty.
/// The data disk's "check me in full at the next start" file (written by
/// authd's Check and repair of C:, removed once checked).
const CHECK_AT_START: &str = "/data/check-at-start";

/// The opened data partition's device (/dev/mapper/transom-data).
const DATA_MAPPED: &str = "transom-data";

/// Asks for the data disk's passphrase on the console (three tries, the
/// typing not shown) and opens it with cryptsetup.
fn unlock_data(dev: &str) -> Result<String, String> {
    use std::io::{BufRead, Write};
    let mut console = fs::OpenOptions::new().read(true).write(true).open(sys::console_path()).map_err(|e| format!("no console to ask on: {e}"))?;
    for attempt in 1..=3 {
        let _ = write!(console, "\nThe data disk is encrypted. Passphrase: ");
        let _ = console.flush();
        // No echo while typing.
        let fd = std::os::fd::AsRawFd::as_raw_fd(&console);
        let mut tio: libc::termios = unsafe { std::mem::zeroed() };
        let have = unsafe { libc::tcgetattr(fd, &mut tio) } == 0;
        let old = tio;
        if have {
            tio.c_lflag &= !libc::ECHO;
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &tio) };
        }
        let mut line = String::new();
        let read = std::io::BufReader::new(&console).read_line(&mut line);
        if have {
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &old) };
        }
        let _ = writeln!(console);
        if read.is_err() || read.as_ref().is_ok_and(|n| *n == 0) {
            return Err("no passphrase was given".into());
        }
        let pass = line.trim_end_matches(['\n', '\r']);
        let mut child = Command::new("/usr/bin/cryptsetup")
            .args(["open", "--key-file=-", dev, DATA_MAPPED])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cryptsetup: {e}"))?;
        let _ = child.stdin.take().map(|mut i| i.write_all(pass.as_bytes()));
        if child.wait().is_ok_and(|s| s.success()) {
            let _ = writeln!(console, "Unlocked.");
            return Ok(format!("/dev/mapper/{DATA_MAPPED}"));
        }
        let _ = writeln!(console, "That passphrase doesn't open it{}.", if attempt < 3 { "; try again" } else { "" });
    }
    Err("three wrong passphrases".into())
}

/// Start over (R15, docs/updates.md): everything on the data disk goes
/// (accounts, their files, settings, programs, logs); the system stays.
/// Settings stages it with the new first account's settings in
/// /data/start-over (an administrator approved it there); the boot menu's
/// "start over" entry sets start_over = yes in GRUB's environment, and the
/// person is asked twice on the console, then the computer starts with no
/// accounts (as the live session; Settings, Accounts adds one).
impl Init {
    fn start_over(&mut self) {
        let staged = Path::new(START_OVER).join("ready").exists();
        let env_path = Path::new(transom_config::updates::GRUBENV);
        let mut env = transom_config::updates::grubenv_parse(&fs::read_to_string(env_path).unwrap_or_default());
        let asked = env.iter().any(|(k, v)| k == "start_over" && v == "yes");
        if asked {
            // Cleared first, so a failure can't ask again at every start.
            env.retain(|(k, _)| k != "start_over");
            if let Err(e) = transom_config::updates::with_medium_writable(|| transom_config::updates::write_env(env_path, &env)) {
                self.warn(&format!("start over: clearing the boot menu's request: {e}"));
            }
        }
        if !staged && !(asked && ask_start_over()) {
            if asked {
                self.log("start over: not confirmed at the console; nothing removed");
            }
            return;
        }
        let mut gone = 0;
        let mut failed = Vec::new();
        for e in fs::read_dir("/data").into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == "lost+found" || (staged && e.path() == Path::new(START_OVER)) {
                continue;
            }
            let p = e.path();
            let r = if p.is_dir() && !p.is_symlink() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
            match r {
                Ok(()) => gone += 1,
                Err(err) => failed.push(format!("{name}: {err}")),
            }
        }
        if staged {
            let config = Path::new("/data/config");
            let _ = fs::create_dir_all(config);
            for f in ["system.ini", "accounts.ini", "passwords.ini"] {
                let from = Path::new(START_OVER).join(f);
                if from.exists() {
                    if let Err(err) = fs::rename(&from, config.join(f)) {
                        failed.push(format!("{f}: {err}"));
                    }
                }
            }
            let _ = fs::set_permissions(config.join("passwords.ini"), std::os::unix::fs::PermissionsExt::from_mode(0o600));
            let _ = fs::remove_dir_all(START_OVER);
        }
        unsafe { libc::sync() };
        self.log(&format!("start over: everything on the data disk removed ({gone} folders and files){}", if staged { "; the new first account's settings put in place" } else { "; no accounts: the live session until one is added" }));
        for f in failed {
            self.warn(&format!("start over: {f}"));
        }
    }
}

/// Where Settings stages a start over (R15).
const START_OVER: &str = "/data/start-over";

/// The boot menu's start over, asked twice on the console.
fn ask_start_over() -> bool {
    use std::io::{BufRead, Write};
    let Ok(mut console) = fs::OpenOptions::new().read(true).write(true).open(sys::console_path()) else { return false };
    let mut ask = |q: &str| -> String {
        let _ = write!(console, "{q}");
        let _ = console.flush();
        let mut line = String::new();
        let _ = std::io::BufReader::new(&console).read_line(&mut line);
        line.trim().to_string()
    };
    let first = ask(
        "\n\nStart over: this removes EVERYTHING on this computer's data disk: every account,\n         everyone's files (Documents, Pictures, Desktop ...), the programs and games\n         installed, Wi-Fi networks and settings. Transom itself stays.\n         Files are deleted, not securely erased. Copy off anything you want to keep first.\n\n         Type yes to go on, anything else to start normally: ",
    );
    if !first.eq_ignore_ascii_case("yes") {
        return false;
    }
    let second = ask("\nTo be sure, type START OVER (in capitals) to remove everything now: ");
    if second != "START OVER" {
        let _ = writeln!(console, "Not removed; starting normally.");
        return false;
    }
    let _ = writeln!(console, "Removing everything on the data disk ...");
    true
}

/// Where a service with `input = yes` reads its console input from
/// (`transom admin service send`).
pub const INPUT_DIR: &str = "/run/transom/input";

/// A service's console input: a named pipe only root can write to, opened
/// for reading and writing, so the service never sees it end.
fn input_pipe(name: &str) -> Result<fs::File, String> {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::create_dir_all(INPUT_DIR);
    let _ = fs::set_permissions(INPUT_DIR, fs::Permissions::from_mode(0o700));
    let path = format!("{INPUT_DIR}/{name}");
    let c = sys::cstr(&path);
    if !Path::new(&path).exists() && unsafe { libc::mkfifo(c.as_ptr(), 0o600) } != 0 {
        return Err(format!("{path}: {}", std::io::Error::last_os_error()));
    }
    fs::OpenOptions::new().read(true).write(true).open(&path).map_err(|e| format!("{path}: {e}"))
}

fn spawn_process(svc: &Service, unit: &str, tty: Option<&str>, step: usize, places: &[(String, bool)]) -> Result<(i32, Option<OwnedFd>, PathBuf, Vec<String>), String> {
    let (dir, warnings) = cgroup::prepare(svc, unit)?;
    let words = &svc.exec[step];
    let mut cmd = Command::new(&words[0]);
    cmd.args(&words[1..]).env_clear().current_dir("/");

    let user = transom_config::lookup_user(&svc.user).ok_or_else(|| format!("there is no user account '{}'", svc.user))?;
    // A service account whose home is in /run (the appliance's management
    // service: /run/manage) has it made for it, its own, as nothing else may
    // write there; it goes at shutdown with the rest of /run.
    if user.uid != 0 && user.home.starts_with("/run/") && !user.home["/run/".len()..].contains(['/', '.']) && !Path::new(&user.home).exists() {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o755).create(&user.home).map_err(|e| format!("{}: {e}", user.home))?;
        let c = sys::cstr(&user.home);
        unsafe { libc::chown(c.as_ptr(), user.uid, user.gid) };
    }
    cmd.env("PATH", "/usr/bin")
        .env("LANG", transom_config::region::current().locale)
        .env("HOME", &user.home)
        .env("USER", &user.name)
        .env("LOGNAME", &user.name)
        .env("SHELL", &user.shell)
        .env("TERM", "linux");
    for (k, v) in &svc.env {
        cmd.env(k, v);
    }
    // A service with its own account switches to it below, after joining
    // its cgroup (which needs root; Command's own uid() would switch before
    // that), keeping only its capabilities, if any; supplementary groups
    // are cleared.
    let keep_caps: u32 = svc.capabilities.iter().fold(0, |m, c| m | (1 << c));
    let switch = (user.uid != 0).then_some((user.uid, user.gid));

    let mut out = None;
    if let Some(t) = tty {
        let dev = fs::OpenOptions::new().read(true).write(true).custom_flags_noctty().open(Path::new("/dev").join(t)).map_err(|e| format!("/dev/{t}: {e}"))?;
        cmd.stdin(Stdio::from(dev.try_clone().map_err(|e| e.to_string())?))
            .stdout(Stdio::from(dev.try_clone().map_err(|e| e.to_string())?))
            .stderr(Stdio::from(dev));
    } else {
        if svc.input {
            cmd.stdin(Stdio::from(input_pipe(&svc.name)?));
        } else {
            cmd.stdin(Stdio::null());
        }
        if svc.log {
            let (r, w) = sys::pipe()?;
            let w2 = w.try_clone().map_err(|e| e.to_string())?;
            cmd.stdout(Stdio::from(w)).stderr(Stdio::from(w2));
            out = Some(r);
        } else {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }

    let procs = sys::cstr(&dir.join("cgroup.procs").display().to_string());
    let want_ctty = tty.is_some();
    let sandbox = !svc.readable.is_empty() || !svc.writable.is_empty();
    let places: Vec<(std::ffi::CString, bool)> = places.iter().map(|(p, w)| (sys::cstr(p), *w)).collect();
    let mut filter = if svc.seccomp { Some(sys::service_filter()) } else { None };
    unsafe {
        cmd.pre_exec(move || {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd < 0 || libc::write(fd, b"0".as_ptr().cast(), 1) != 1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(fd);
            libc::setsid();
            if want_ctty {
                libc::ioctl(0, libc::TIOCSCTTY, 1);
            }
            if let Some((uid, gid)) = switch {
                sys::drop_to_keeping(uid, gid, keep_caps)?;
            }
            if sandbox {
                sys::landlock(&places)?;
            }
            if let Some(f) = filter.as_mut() {
                sys::install_filter(f)?;
            }
            Ok(())
        });
    }
    let child = cmd.spawn().map_err(|e| format!("{}: {e}", words[0]))?;
    Ok((child.id() as i32, out, dir, warnings))
}

trait NoCtty {
    fn custom_flags_noctty(&mut self) -> &mut Self;
}

impl NoCtty for fs::OpenOptions {
    fn custom_flags_noctty(&mut self) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::custom_flags(self, libc::O_NOCTTY)
    }
}

/// Generates /etc/passwd, group and shadow (in /run/transom/etc) from the
/// built-in accounts and, with `user_accounts`, /config/accounts.ini.
/// Returns the problem in the account files, if any.
/// A service that may read /etc may also read the files its links lead to
/// outside it: the DNS servers file (/etc/resolv.conf -> /run/transom/
/// resolv.conf, which dhcpcd writes), the hosts file, the time zone, the
/// machine id. Landlock checks the file a link leads to, not the link, so
/// without this a sandboxed service could look up no names at all (the
/// time service never set the clock on the Dell M4700: roadmap step 15).
/// Only files are added, never folders.
fn add_etc_links(places: &mut Vec<(String, bool)>, etc: &Path) {
    let etc_s = etc.display().to_string();
    if !places.iter().any(|(p, _)| *p == etc_s) {
        return;
    }
    let Ok(dir) = fs::read_dir(etc) else { return };
    let mut targets: Vec<String> = dir
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_symlink()).unwrap_or(false))
        .filter_map(|e| fs::read_link(e.path()).ok())
        .filter(|t| t.is_absolute() && fs::metadata(t).map(|m| m.is_file()).unwrap_or(false))
        .filter(|t| !places.iter().any(|(p, _)| t.starts_with(p)))
        .map(|t| t.display().to_string())
        .collect();
    targets.sort();
    targets.dedup();
    places.extend(targets.into_iter().map(|t| (t, false)));
}

/// Until R12 the StepHub account (uid 91) had the seat group's number as
/// its group, and the game servers' account (uid 90) the network group's
/// (defaults/accounts.ini). Their files on the data disk get the accounts'
/// own groups: only files of that account with the old group, without
/// following links, a folder after what is in it, so a start cut short
/// carries on next time; a folder already moved isn't walked again.
fn fix_service_groups() -> Vec<String> {
    let mut done = Vec::new();
    for (account, base, old) in [("stephub", transom_config::STEPHUB_DIR, 91u32), ("gameservers", transom_config::GAMESERVERS_DIR, 90)] {
        let Some(u) = transom_config::lookup_user(account) else { continue };
        if u.gid == old || u.uid != old {
            continue;
        }
        let Ok(dir) = fs::read_dir(base) else { continue };
        let mut n = 0u64;
        for e in dir.flatten() {
            n += regroup(&e.path(), u.uid, old, u.gid);
        }
        if n > 0 {
            done.push(format!("accounts: {n} files of {account} moved from group {old} to its own group {} (R12)", u.gid));
        }
    }
    done
}

fn regroup(p: &Path, uid: u32, old: u32, new: u32) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if m.uid() != uid || m.gid() != old {
        return 0;
    }
    let mut n = 0;
    if m.is_dir() {
        if let Ok(dir) = fs::read_dir(p) {
            for e in dir.flatten() {
                n += regroup(&e.path(), uid, old, new);
            }
        }
    }
    if let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) {
        if unsafe { libc::lchown(c.as_ptr(), uid, new) } == 0 {
            n += 1;
        }
    }
    n
}

fn write_accounts(user_accounts: bool) -> Result<Option<String>, String> {
    use transom_config::accounts::{self, Accounts};
    let users = user_accounts.then(|| Path::new(accounts::ACCOUNTS));
    let (acc, problem) = Accounts::load(Path::new(accounts::DEFAULTS), users).map_err(|e| e.to_string())?;
    let mut note = problem.map(|p| p.error.to_string());
    let passwords = if user_accounts {
        accounts::load_passwords(Path::new(accounts::PASSWORDS)).unwrap_or_else(|e| {
            note.get_or_insert(format!("{e} (no password works until it is fixed)"));
            Vec::new()
        })
    } else {
        Vec::new()
    };
    accounts::write_etc(Path::new(accounts::ETC), &acc, &passwords).map_err(|e| format!("{}: {e}", accounts::ETC))?;
    Ok(note)
}

/// Runs a short helper program in the init cgroup and returns its output.
/// A number from `tune2fs -l`'s listing ("Block count:  56145920").
fn superblock_number(info: &str, key: &str) -> Option<u64> {
    info.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.trim().parse().ok())
}

fn helper(prog: &str, args: &[&str]) -> Result<String, String> {
    let procs = sys::cstr(&format!("{CGROUP_ROOT}/{INIT_GROUP}/cgroup.procs"));
    let mut cmd = Command::new(prog);
    cmd.args(args).env_clear().env("PATH", "/usr/bin").stdin(Stdio::null()).stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(move || {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                libc::write(fd, b"0".as_ptr().cast(), 1);
                libc::close(fd);
            }
            Ok(())
        });
    }
    let out = cmd.output().map_err(|e| format!("{prog}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{prog} {}", sys::describe_status(out.status.into_raw_status()).1));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Runs a program with its output on the console (a disk check's progress),
/// in init's own cgroup; its exit code, or None if it didn't run.
fn on_console(prog: &str, args: &[&str]) -> Option<i32> {
    let procs = sys::cstr(&format!("{CGROUP_ROOT}/{INIT_GROUP}/cgroup.procs"));
    let console = fs::OpenOptions::new().write(true).open(sys::console_path()).ok()?;
    let mut cmd = Command::new(prog);
    cmd.args(args).env_clear().env("PATH", "/usr/bin").env("TERM", "linux").stdin(Stdio::null()).stdout(console.try_clone().ok()?).stderr(console);
    unsafe {
        cmd.pre_exec(move || {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                libc::write(fd, b"0".as_ptr().cast(), 1);
                libc::close(fd);
            }
            Ok(())
        });
    }
    cmd.status().ok()?.code()
}

trait RawStatus {
    fn into_raw_status(self) -> libc::c_int;
}

impl RawStatus for std::process::ExitStatus {
    fn into_raw_status(self) -> libc::c_int {
        std::os::unix::process::ExitStatusExt::into_raw(self)
    }
}

/// The disk an installed system starts from: the one holding the partition
/// named TRANSOM-SYSTEM mounted at /run/medium (None on the live disc).
fn system_disk() -> Option<String> {
    let info = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let dev = info.lines().find_map(|l| {
        let f: Vec<&str> = l.split(' ').collect();
        let dash = f.iter().position(|x| *x == "-")?;
        (f.get(4) == Some(&"/run/medium")).then(|| f.get(dash + 2).map(|s| s.to_string())).flatten()
    })?;
    let name = dev.strip_prefix("/dev/")?;
    let uevent = fs::read_to_string(format!("/sys/class/block/{name}/uevent")).ok()?;
    if !uevent.lines().any(|l| l == "PARTNAME=TRANSOM-SYSTEM") {
        return None;
    }
    disk_of(&dev)
}

/// The whole disk a partition is on (sda for /dev/sda2); for an opened
/// encrypted volume (/dev/mapper/NAME), the disk of the partition under it.
fn disk_of(dev: &str) -> Option<String> {
    let real = fs::canonicalize(dev).ok()?;
    let name = real.file_name()?.to_string_lossy().into_owned();
    if name.starts_with("dm-") {
        let under = fs::read_dir(format!("/sys/class/block/{name}/slaves")).ok()?.flatten().next()?.file_name();
        return disk_of(&format!("/dev/{}", under.to_string_lossy()));
    }
    let real = fs::canonicalize(format!("/sys/class/block/{name}")).ok()?;
    if !real.join("partition").exists() {
        return None;
    }
    real.parent()?.file_name().map(|n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn superblock_numbers() {
        // The M4700's data disk (tune2fs -l), 5% kept.
        let info = "Filesystem volume name:   TRANSOM-DATA\nBlock count:              56145920\nReserved block count:     2807296\nFree blocks:              123\n";
        assert_eq!(super::superblock_number(info, "Block count:"), Some(56145920));
        assert_eq!(super::superblock_number(info, "Reserved block count:"), Some(2807296));
        assert_eq!(super::superblock_number(info, "Overhead clusters:"), None);
    }

    #[test]
    fn devname_list() {
        let l = "# Device nodes to trigger on-demand module loading.\nfuse fuse c10:229\ntun net/tun c10:200\nloop loop-control c10:237\nbad ../etc/x c1:1\nodd odd x1:2\n";
        assert_eq!(super::parse_devname(l), vec![("fuse", 'c', 10, 229), ("net/tun", 'c', 10, 200), ("loop-control", 'c', 10, 237)]);
    }

    #[test]
    fn etc_links_readable() {
        let base = std::env::temp_dir().join(format!("transom-etc-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (etc, run, usr) = (base.join("etc"), base.join("run"), base.join("usr"));
        for d in [&etc, &run, &usr] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(run.join("resolv.conf"), "nameserver 192.0.2.1\n").unwrap();
        std::fs::write(usr.join("zone"), "").unwrap();
        std::os::unix::fs::symlink(run.join("resolv.conf"), etc.join("resolv.conf")).unwrap();
        std::os::unix::fs::symlink(usr.join("zone"), etc.join("localtime")).unwrap();
        std::os::unix::fs::symlink(&run, etc.join("a-folder")).unwrap();
        std::os::unix::fs::symlink(run.join("missing"), etc.join("broken")).unwrap();
        std::os::unix::fs::symlink("zone", etc.join("relative")).unwrap();
        let s = |p: &std::path::Path| p.display().to_string();
        // /etc readable: the DNS file is added; the zone is already under a
        // readable place; folders, broken and relative links are not added.
        let mut places = vec![(s(&usr), false), (s(&etc), false)];
        super::add_etc_links(&mut places, &etc);
        assert_eq!(places, vec![(s(&usr), false), (s(&etc), false), (s(&run.join("resolv.conf")), false)]);
        // Without /etc, nothing.
        let mut places = vec![(s(&usr), false)];
        super::add_etc_links(&mut places, &etc);
        assert_eq!(places, vec![(s(&usr), false)]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn timestamp_shape() {
        let t = super::sys::timestamp();
        assert_eq!(t.len(), 19);
        assert_eq!(&t[4..5], "-");
        assert_eq!(&t[13..14], ":");
    }
}
