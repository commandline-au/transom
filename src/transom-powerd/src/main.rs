//! transom-powerd: the power service (docs/hardware.md, Power).
//!
//! Acts on the power and sleep buttons and the lid as `[power]` says,
//! warns about a low battery and acts when it is critical, puts the
//! computer to sleep, sets the screen brightness and the power mode.
//!
//! Requests on /run/transom/power.sock, one line each:
//!   status                      one line: ac=yes battery=87 state=... (anyone)
//!   watch                       stay connected and be told of changes (anyone):
//!                               `status ...`, `sleeping`, `woke`, `lock`,
//!                               `battery-low N`, `battery-critical N`
//!   watch-sleep                 the same, and `sleeping` waits (up to 2
//!                               seconds) for a `ready` line back, so the
//!                               desktop can lock the screen first
//!   brightness N|up|down        percent, or a 10% step
//!   profile power-saver|balanced|performance
//!   sleep | hibernate           now
//!   idle                        the desktop has been idle for its sleep time
//!                               (refused while something keeps it awake)
//!   wake-at SECONDS BATTERY     the desktop's next alarm (R16, the Clock
//!                               app): sleeping arms the computer's clock to
//!                               wake it then (/sys/class/rtc/rtc0/wakealarm),
//!                               on mains power, and on battery only when
//!                               BATTERY is `yes`; 0 clears it. Not for
//!                               hibernation: nothing wakes a computer that
//!                               is off.
//!   stay-awake WHY              stay connected: while connected, being idle
//!                               doesn't put the computer to sleep (a copy
//!                               in File Explorer, as Windows' copies do).
//!                               The screen still turns off, and the lid,
//!                               the buttons and `sleep` still work.
//! The changing requests are for the desktop session on the console (and
//! root); anyone else is refused.

mod input;
mod sysfs;

use std::collections::BTreeMap;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use transom_config::power::{Action, Power, Profile};
use transom_config::{Config, seat};

/// The NVIDIA driver's sleep control (while it is loaded).
const NVIDIA_SUSPEND: &str = "/proc/driver/nvidia/suspend";

/// Seconds since start-up, counting time asleep (Instant doesn't).
fn boot_time() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) };
    ts.tv_sec as u64
}

const SOCKET: &str = "/run/transom/power.sock";
/// Connections kept open at once (watching, or keeping the computer awake).
const MAX_KEPT: usize = 64;
/// The power mode chosen from the desktop, kept across restarts, with the
/// settings it was chosen over: changing those in Settings ends it.
const CHOSEN: &str = "/config/power-mode";
const SYS: &str = "/sys";

fn greeter_uid() -> Option<u32> {
    let name = std::ffi::CString::new("greeter").ok()?;
    let pw = unsafe { libc::getpwnam(name.as_ptr()) };
    (!pw.is_null()).then(|| unsafe { (*pw).pw_uid })
}

fn log(msg: &str) {
    println!("{msg}");
}

struct Watcher {
    stream: UnixStream,
    /// Wants `sleeping` held until it answers `ready`.
    delays: bool,
}

struct State {
    power: Power,
    /// When system.ini had changed last as `power` was read: a change made
    /// since (Settings, transom admin config set) is read before the next
    /// event is acted on, so the lid and buttons follow it at once.
    power_stamp: Option<std::time::SystemTime>,
    supply: sysfs::Supply,
    /// The mode chosen from the desktop, or None for system.ini's.
    chosen: Option<Profile>,
    /// Game Mode holds the performance mode (transom-authd's gamemode.rs).
    game: bool,
    applied: Option<Profile>,
    backlight: Option<PathBuf>,
    inputs: BTreeMap<String, input::Device>,
    watchers: Vec<Watcher>,
    /// Connections keeping the computer awake, with why.
    awake: Vec<(UnixStream, String)>,
    warned_low: bool,
    acted_critical: bool,
    last_status: String,
    /// The desktop's next alarm (Unix seconds) and whether it may wake the
    /// computer on battery (`wake-at`).
    wake_at: Option<(u64, bool)>,
}

/// The computer's clock's wake alarm.
const WAKEALARM: &str = "/sys/class/rtc/rtc0/wakealarm";

/// Whether an alarm should wake the computer from this sleep: it is still
/// ahead, and the computer is on mains power (or has none to tell), or
/// the person allowed waking on battery.
pub fn wake_wanted(wake: Option<(u64, bool)>, now: u64, ac: Option<bool>) -> Option<u64> {
    let (at, battery) = wake?;
    (at > now + 5 && (ac != Some(false) || battery)).then_some(at)
}

/// `[power]` from system.ini (the built-in settings when it can't be read).
fn load_power() -> Power {
    match Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))) {
        Ok(l) => {
            for w in &l.warnings {
                log(&format!("ignoring {}: {w}", transom_config::OVERRIDES));
            }
            l.config.power
        }
        Err(e) => {
            log(&format!("settings: {e}; using the built-in power settings"));
            transom_config::power::power(&transom_ini::Document::parse("", "none").unwrap()).unwrap()
        }
    }
}

/// What CHOSEN holds: "performance over balanced power-saver".
fn chosen_text(p: Profile, over: &Power) -> String {
    format!("{} over {} {}\n", p.word(), over.profile.word(), over.profile_on_battery.word())
}

/// The mode in CHOSEN, unless the settings have changed since.
fn chosen_over(text: &str, now: &Power) -> Option<Profile> {
    let p = Profile::parse(text.split_whitespace().next()?)?;
    (text.trim() == chosen_text(p, now).trim()).then_some(p)
}

/// When system.ini last changed (None: it isn't there).
fn settings_stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(transom_config::OVERRIDES).and_then(|m| m.modified()).ok()
}

fn main() {
    let power_stamp = settings_stamp();
    let power = load_power();
    // Brightness keys are left to the desktop (see transom-powerd.conf in
    // modprobe.d), so they never move twice.
    let root = Path::new(SYS);
    let chosen = std::fs::read_to_string(CHOSEN).ok().and_then(|s| chosen_over(&s, &power));
    let mut st = State {
        power,
        power_stamp,
        supply: sysfs::supply(root),
        chosen,
        game: false,
        applied: None,
        backlight: sysfs::backlight(root),
        inputs: input::scan(),
        watchers: Vec::new(),
        awake: Vec::new(),
        warned_low: false,
        acted_critical: false,
        last_status: String::new(),
        wake_at: None,
    };
    for (n, d) in &st.inputs {
        log(&format!("listening to {n} ({}){}", d.name, if d.lid { ", the lid" } else { "" }));
    }
    if let Some(b) = &st.backlight {
        log(&format!("screen brightness: {}", b.display()));
    }
    let controls = sysfs::profile_controls(root);
    log(&format!(
        "sleep: {}; hibernate: {}; power modes change: {}",
        if sysfs::can_sleep(root) { "yes" } else { "no" },
        if sysfs::can_hibernate(root) { "yes" } else { "no (no swap set up for it)" },
        if controls.is_empty() { "nothing on this computer".to_string() } else { controls.join(", ") }
    ));
    st.apply_profile();
    st.check_battery();

    let _ = std::fs::remove_file(SOCKET);
    let listener = match UnixListener::bind(SOCKET) {
        Ok(l) => l,
        Err(e) => {
            log(&format!("can't listen on {SOCKET}: {e}"));
            std::process::exit(1);
        }
    };
    let _ = std::fs::set_permissions(SOCKET, std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let events = uevents();

    loop {
        // Fixed slots first: the socket, device events; then input devices
        // and watchers, rebuilt each turn because both come and go.
        let mut fds = vec![
            libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: events.unwrap_or(-1), events: libc::POLLIN, revents: 0 },
        ];
        let names: Vec<String> = st.inputs.keys().cloned().collect();
        for n in &names {
            fds.push(libc::pollfd { fd: st.inputs[n].fd.as_raw_fd(), events: libc::POLLIN, revents: 0 });
        }
        for w in &st.watchers {
            fds.push(libc::pollfd { fd: w.stream.as_raw_fd(), events: libc::POLLIN, revents: 0 });
        }
        for (a, _) in &st.awake {
            fds.push(libc::pollfd { fd: a.as_raw_fd(), events: libc::POLLIN, revents: 0 });
        }
        // On battery the charge is checked every minute; otherwise only the
        // kernel's power-supply events wake this service.
        let timeout = if st.supply.on_battery() { 60_000 } else { -1 };
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if n < 0 {
            continue;
        }
        // read [power] again when system.ini changed since (it used to be read
        // only at start: the lid set to "Do nothing" in Settings still slept)
        let stamp = settings_stamp();
        if stamp != st.power_stamp {
            let power = load_power();
            if (power.profile, power.profile_on_battery) != (st.power.profile, st.power.profile_on_battery) {
                st.chosen = None;
                let _ = std::fs::remove_file(CHOSEN);
            }
            st.power = power;
            st.power_stamp = stamp;
            st.apply_profile();
            log("system.ini changed: power settings read again");
        }
        if n == 0 {
            st.check_battery();
            continue;
        }
        if fds[0].revents & libc::POLLIN != 0 {
            if let Ok((conn, _)) = listener.accept() {
                st.answer(conn);
            }
        }
        if fds[1].revents & libc::POLLIN != 0 {
            st.device_events(fds[1].fd);
        }
        let mut happened = Vec::new();
        for (i, n) in names.iter().enumerate() {
            let re = fds[2 + i].revents;
            if re & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                st.inputs.remove(n);
            } else if re & libc::POLLIN != 0 {
                if let Some(d) = st.inputs.get(n) {
                    happened.extend(input::read(d));
                }
            }
        }
        let base = 2 + names.len();
        let mut gone = Vec::new();
        for i in 0..st.watchers.len() {
            if fds.get(base + i).is_some_and(|f| f.revents != 0) {
                // A watcher only ever closes or says `ready` (read and
                // dropped here outside a sleep).
                let mut b = [0u8; 64];
                let r = unsafe { libc::recv(st.watchers[i].stream.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), libc::MSG_DONTWAIT) };
                if r == 0 || (r < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EAGAIN)) {
                    gone.push(i);
                }
            }
        }
        for i in gone.into_iter().rev() {
            st.watchers.remove(i);
        }
        // A program keeping the computer awake lets go by closing.
        let base = base + st.watchers.len();
        let mut gone = Vec::new();
        for i in 0..st.awake.len() {
            if fds.get(base + i).is_some_and(|f| f.revents != 0) {
                let mut b = [0u8; 64];
                let r = unsafe { libc::recv(st.awake[i].0.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), libc::MSG_DONTWAIT) };
                if r == 0 || (r < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EAGAIN)) {
                    gone.push(i);
                }
            }
        }
        let let_go = !gone.is_empty();
        for i in gone.into_iter().rev() {
            let (_, why) = st.awake.remove(i);
            log(&format!("no longer kept awake: {why}"));
        }
        if let_go {
            st.changed();
        }
        for ev in happened {
            st.event(ev);
        }
    }
}

/// The kernel's device events: batteries and adapters changing, input
/// devices coming and going.
fn uevents() -> Option<i32> {
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, libc::NETLINK_KOBJECT_UEVENT);
        if fd < 0 {
            return None;
        }
        let mut addr: libc::sockaddr_nl = std::mem::zeroed();
        addr.nl_family = libc::AF_NETLINK as u16;
        addr.nl_groups = 1;
        if libc::bind(fd, (&addr as *const libc::sockaddr_nl).cast(), std::mem::size_of::<libc::sockaddr_nl>() as u32) != 0 {
            return None;
        }
        Some(fd)
    }
}

impl State {
    fn on_battery(&self) -> bool {
        self.supply.on_battery()
    }

    fn profile(&self) -> Profile {
        if self.game {
            return Profile::Performance;
        }
        self.chosen.unwrap_or(if self.on_battery() { self.power.profile_on_battery } else { self.power.profile })
    }

    fn apply_profile(&mut self) {
        let p = self.profile();
        if self.applied == Some(p) {
            return;
        }
        self.applied = Some(p);
        let done = sysfs::apply_profile(Path::new(SYS), p);
        log(&format!("power mode {}: {}", p.word(), if done.is_empty() { "nothing to change on this computer".to_string() } else { done.join(", ") }));
    }

    fn status(&self) -> String {
        let s = &self.supply;
        let root = Path::new(SYS);
        let lid = self.inputs.values().find(|d| d.lid).map(|d| if input::lid_closed(d) { "closed" } else { "open" }).unwrap_or("none");
        format!(
            "status ac={} battery={} state={} left={} brightness={} profile={} control={} sleep={} hibernate={} lid={} awake={}",
            match s.ac {
                Some(true) => "yes",
                Some(false) => "no",
                None => "none",
            },
            s.percent.map_or("none".to_string(), |p| p.to_string()),
            if s.state.is_empty() { "none" } else { &s.state },
            s.minutes.map_or("-".to_string(), |m| m.to_string()),
            self.backlight.as_deref().and_then(sysfs::brightness).map_or("none".to_string(), |b| b.to_string()),
            self.profile().word(),
            {
                let c = sysfs::profile_controls(root);
                if c.is_empty() { "none".to_string() } else { c.join(",") }
            },
            if sysfs::can_sleep(root) { "yes" } else { "no" },
            if sysfs::can_hibernate(root) { "yes" } else { "no" },
            lid,
            self.awake.len()
        )
    }

    fn broadcast(&mut self, line: &str) {
        self.watchers.retain_mut(|w| writeln!(w.stream, "{line}").is_ok());
    }

    /// Tells watchers if anything they show has changed.
    fn changed(&mut self) {
        let s = self.status();
        if s != self.last_status {
            self.last_status = s.clone();
            self.broadcast(&s);
        }
    }

    fn device_events(&mut self, fd: i32) {
        let mut buf = vec![0u8; 8192];
        let mut supply = false;
        loop {
            let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
            if n <= 0 {
                break;
            }
            let msg = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
            let fields: Vec<&str> = msg.split('\0').collect();
            let get = |k: &str| fields.iter().find_map(|f| f.strip_prefix(k));
            match get("SUBSYSTEM=") {
                Some("power_supply") => supply = true,
                Some("input") => {
                    if let Some(ev) = get("DEVNAME=").and_then(|d| d.strip_prefix("input/")).filter(|d| d.starts_with("event")) {
                        match get("ACTION=") {
                            Some("add") => {
                                if let Some(d) = input::open(ev) {
                                    log(&format!("listening to {ev} ({})", d.name));
                                    self.inputs.insert(ev.to_string(), d);
                                }
                            }
                            Some("remove") => {
                                self.inputs.remove(ev);
                            }
                            _ => {}
                        }
                    }
                }
                Some("backlight") => self.backlight = sysfs::backlight(Path::new(SYS)),
                _ => {}
            }
        }
        if supply {
            self.check_battery();
        }
    }

    fn check_battery(&mut self) {
        let was = self.supply.on_battery();
        self.supply = sysfs::supply(Path::new(SYS));
        if was != self.on_battery() {
            log(if self.on_battery() { "running on battery" } else { "plugged in" });
        }
        self.apply_profile();
        if let Some(p) = self.supply.percent.filter(|_| self.on_battery()) {
            if p <= self.power.critical_battery && !self.acted_critical {
                self.acted_critical = true;
                self.broadcast(&format!("battery-critical {p}"));
                let mut action = self.power.critical_action;
                if action == Action::Hibernate && !sysfs::can_hibernate(Path::new(SYS)) {
                    action = Action::Shutdown;
                }
                log(&format!("battery critical ({p}%): {}", action.word()));
                self.act(action, "the battery is nearly empty");
            } else if p <= self.power.low_battery && !self.warned_low {
                self.warned_low = true;
                log(&format!("battery low ({p}%)"));
                self.broadcast(&format!("battery-low {p}"));
            }
        } else {
            self.warned_low = false;
            self.acted_critical = false;
        }
        self.changed();
    }

    fn event(&mut self, ev: input::Event) {
        match ev {
            input::Event::PowerButton => {
                log(&format!("power button: {}", self.power.power_button.word()));
                self.act(self.power.power_button, "the power button was pressed");
            }
            input::Event::SleepButton => {
                log("sleep button");
                self.act(Action::Sleep, "the sleep button was pressed");
            }
            input::Event::Lid(closed) => {
                if closed {
                    let a = if sysfs::external_screen(Path::new(SYS)) {
                        self.power.lid_docked
                    } else if self.on_battery() {
                        self.power.lid
                    } else {
                        self.power.lid_on_ac
                    };
                    log(&format!("lid closed: {}", a.word()));
                    self.act(a, "the lid was closed");
                } else {
                    log("lid opened");
                }
                self.changed();
            }
        }
    }

    fn act(&mut self, a: Action, why: &str) {
        match a {
            Action::Nothing => {}
            Action::Lock => self.broadcast("lock"),
            Action::Sleep => self.sleep("mem", why),
            Action::Hibernate => {
                if sysfs::can_hibernate(Path::new(SYS)) {
                    self.sleep("disk", why);
                } else {
                    log("can't hibernate (no swap set up for it); sleeping instead");
                    self.sleep("mem", why);
                }
            }
            Action::Shutdown => {
                log(&format!("switching off: {why}"));
                // Process 1 switches off on SIGUSR2 (docs/system-ini.md).
                unsafe { libc::kill(1, libc::SIGUSR2) };
            }
        }
    }

    /// Sleeps (`mem`) or hibernates (`disk`): watchers are told first, so
    /// the desktop can lock the screen; this returns once the computer wakes.
    fn sleep(&mut self, state: &str, why: &str) {
        if !sysfs::can_sleep(Path::new(SYS)) && state == "mem" {
            log("this computer can't sleep (the firmware offers no sleep state)");
            return;
        }
        log(&format!("going to sleep ({state}): {why}"));
        self.broadcast("sleeping");
        // Wait (briefly) for the desktop to say it has locked the screen.
        let until = Instant::now() + Duration::from_secs(2);
        let mut waiting: Vec<usize> = (0..self.watchers.len()).filter(|&i| self.watchers[i].delays).collect();
        while !waiting.is_empty() && Instant::now() < until {
            let mut fds: Vec<libc::pollfd> = waiting.iter().map(|&i| libc::pollfd { fd: self.watchers[i].stream.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
            let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, left.max(1)) } <= 0 {
                break;
            }
            let done: Vec<usize> = fds.iter().zip(&waiting).filter(|(f, _)| f.revents != 0).map(|(_, &i)| i).collect();
            for i in done {
                let mut b = [0u8; 64];
                unsafe { libc::recv(self.watchers[i].stream.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), libc::MSG_DONTWAIT) };
                waiting.retain(|&w| w != i);
            }
        }
        unsafe { libc::sync() };
        // The NVIDIA driver (docs/hardware.md) saves the cards' video memory
        // when told, before the kernel sleeps (its own suspend callbacks
        // alone keep only a little of it, and a Wayland desktop would wake
        // to garbled windows); it is told again on waking.
        let nvidia = Path::new(NVIDIA_SUSPEND).exists();
        if nvidia && let Err(e) = std::fs::write(NVIDIA_SUSPEND, if state == "disk" { "hibernate" } else { "suspend" }) {
            log(&format!("not sleeping: the NVIDIA driver couldn't save the graphics card's memory ({e})"));
            let _ = std::fs::write(NVIDIA_SUSPEND, "resume");
            self.broadcast("woke");
            return;
        }
        // An alarm set in the Clock app wakes the computer from sleep.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let wake = if state == "mem" { wake_wanted(self.wake_at, now, self.supply.ac) } else { None };
        if let Some(at) = wake {
            // The kernel takes a new time only after the old one is cleared.
            let armed = std::fs::write(WAKEALARM, "0").and_then(|_| std::fs::write(WAKEALARM, at.to_string()));
            match armed {
                Ok(()) => log(&format!("the clock wakes the computer in {} min for an alarm", (at - now) / 60)),
                Err(e) => log(&format!("an alarm can't wake this computer ({WAKEALARM}: {e})")),
            }
        }
        let started = boot_time();
        let r = std::fs::write("/sys/power/state", state);
        if wake.is_some() {
            let _ = std::fs::write(WAKEALARM, "0");
        }
        match r {
            Ok(()) => log(&format!("woke up after {}s", boot_time().saturating_sub(started))),
            Err(e) => log(&format!("going to sleep failed: {e}")),
        }
        if nvidia && let Err(e) = std::fs::write(NVIDIA_SUSPEND, "resume") {
            log(&format!("the NVIDIA driver didn't take the wake-up ({e})"));
        }
        self.broadcast("woke");
        self.supply = sysfs::supply(Path::new(SYS));
        self.check_battery();
    }

    /// The desktop session on the console and root may change things; the
    /// sign-in screen (the 'greeter' account) may only put the computer to
    /// sleep, as Windows' sign-in screen does.
    fn allowed(conn: &UnixStream, verb: &str) -> bool {
        match transom_config::proto::peer(conn) {
            Ok((0, _)) => true,
            Ok((uid, _)) if seat::seat_user() == Some(uid) => true,
            Ok((uid, _)) => matches!(verb, "idle" | "sleep") && greeter_uid() == Some(uid),
            Err(_) => false,
        }
    }

    fn answer(&mut self, conn: UnixStream) {
        // One line within a second in all (powerd answers on one thread:
        // a client trickling bytes would hold back the lid and power button).
        let Some(line) = transom_config::proto::read_line_within(&conn, 512, Duration::from_secs(1)) else { return };
        let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
        let words: Vec<&str> = line.split_whitespace().collect();
        let mut w = &conn;
        let reply = match words.as_slice() {
            ["status"] => Ok(self.status()),
            ["watch"] | ["watch-sleep"] if self.watchers.len() + self.awake.len() >= MAX_KEPT => {
                let _ = writeln!(w, "error: too many watching");
                return;
            }
            ["watch"] | ["watch-sleep"] => {
                let _ = writeln!(w, "{}", self.status());
                let _ = conn.set_nonblocking(true);
                self.watchers.push(Watcher { stream: conn, delays: words[0] == "watch-sleep" });
                return;
            }
            _ if !Self::allowed(&conn, words.first().copied().unwrap_or("")) => Err("only the person signed in at this computer can do that".to_string()),
            ["brightness", v] => self.set_brightness(v),
            // Game Mode, from transom-authd only (root): the performance
            // mode while a game runs, then back to the one before.
            ["game", on @ ("on" | "off")] if transom_config::proto::peer(&conn).is_ok_and(|(u, _)| u == 0) => {
                self.game = *on == "on";
                log(&format!("game mode {}", if self.game { "on: performance power mode" } else { "off" }));
                self.apply_profile();
                Ok(self.status())
            }
            ["game", ..] => Err("only Game Mode (transom-authd) can do that".into()),
            ["profile", p] => match Profile::parse(p) {
                Some(p) => {
                    self.chosen = Some(p);
                    let _ = std::fs::write(CHOSEN, chosen_text(p, &self.power));
                    self.apply_profile();
                    Ok(self.status())
                }
                None => Err("power modes are power-saver, balanced and performance".into()),
            },
            ["idle"] if !self.awake.is_empty() => {
                let why: Vec<&str> = self.awake.iter().map(|(_, w)| w.as_str()).collect();
                log(&format!("idle, but not sleeping: {}", why.join("; ")));
                Err(format!("kept awake: {}", why.join("; ")))
            }
            ["wake-at", at, battery] => match at.parse::<u64>() {
                Ok(0) => {
                    self.wake_at = None;
                    Ok(self.status())
                }
                Ok(t) => {
                    self.wake_at = Some((t, *battery == "yes"));
                    Ok(self.status())
                }
                Err(_) => Err("wake-at takes a time in seconds since 1970".into()),
            },
            ["stay-awake", ..] if self.watchers.len() + self.awake.len() >= MAX_KEPT => Err("too many programs are keeping the computer awake".into()),
            ["stay-awake", ..] => {
                let why = line.trim().strip_prefix("stay-awake").unwrap_or("").trim();
                let why = if why.is_empty() { "a program".to_string() } else { why.chars().take(80).collect() };
                log(&format!("kept awake: {why}"));
                let _ = writeln!(w, "ok");
                let _ = conn.set_nonblocking(true);
                self.awake.push((conn, why));
                self.changed();
                return;
            }
            ["sleep"] | ["idle"] => {
                let _ = writeln!(w, "ok");
                drop(conn);
                self.sleep("mem", if words[0] == "idle" { "the computer was idle" } else { "asked from the desktop" });
                self.changed();
                return;
            }
            ["hibernate"] => {
                if !sysfs::can_hibernate(Path::new(SYS)) {
                    Err("this computer can't hibernate: no swap space is set up for it".into())
                } else {
                    let _ = writeln!(w, "ok");
                    drop(conn);
                    self.sleep("disk", "asked from the desktop");
                    return;
                }
            }
            _ => Err(format!("unknown request '{}'", line.trim())),
        };
        let _ = match reply {
            Ok(t) => writeln!(w, "{t}"),
            Err(e) => writeln!(w, "error {e}"),
        };
        self.changed();
    }

    fn set_brightness(&mut self, v: &str) -> Result<String, String> {
        let Some(dev) = self.backlight.clone() else { return Err("this screen's brightness can't be set from here".into()) };
        let now = sysfs::brightness(&dev).unwrap_or(50);
        let want = match v {
            "up" => (now / 10 + 1) * 10,
            "down" => now.saturating_sub(1) / 10 * 10,
            n => n.trim_end_matches('%').parse::<u32>().map_err(|_| format!("'{n}' is not a percentage"))?,
        };
        sysfs::set_brightness(&dev, want.min(100)).map_err(|e| format!("setting the brightness: {e}"))?;
        Ok(self.status())
    }
}

#[cfg(test)]
mod tests {
    use super::{chosen_over, chosen_text, wake_wanted, Profile};

    #[test]
    fn a_chosen_mode_lasts_until_the_settings_change() {
        let power = |text: &str| transom_config::power::power(&transom_ini::Document::parse(text, "t").unwrap()).unwrap();
        let was = power("");
        let text = chosen_text(Profile::Performance, &was);
        assert_eq!(chosen_over(&text, &was), Some(Profile::Performance));
        assert_eq!(chosen_over(&text, &power("[power]\nlid = lock\n")), Some(Profile::Performance));
        assert_eq!(chosen_over(&text, &power("[power]\nprofile = power-saver\n")), None);
        assert_eq!(chosen_over("rubbish", &was), None);
    }

    #[test]
    fn alarms_wake_on_mains_and_on_battery_when_allowed() {
        let now = 1_000_000;
        assert_eq!(wake_wanted(Some((now + 600, false)), now, Some(true)), Some(now + 600));
        assert_eq!(wake_wanted(Some((now + 600, false)), now, None), Some(now + 600));
        assert_eq!(wake_wanted(Some((now + 600, false)), now, Some(false)), None);
        assert_eq!(wake_wanted(Some((now + 600, true)), now, Some(false)), Some(now + 600));
        // Past (or about to pass): nothing to wake for.
        assert_eq!(wake_wanted(Some((now + 2, true)), now, Some(true)), None);
        assert_eq!(wake_wanted(None, now, Some(true)), None);
    }
}
