//! Task Manager (Ctrl+Shift+Esc): every process with what started it (as
//! `transom ps` shows, design 1 rule 2), performance graphs, the startup
//! items from system.ini and the services transom-init runs.
//!
//! It samples /proc once a second while open. Ending another user's or a
//! system process, and changing services or startup items, go through
//! transom-authd, which asks on the secure prompt.

use crate::{Graph, ProcRow, ServiceRow, TaskManagerWindow};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use transom_config::procs;

const HISTORY: usize = 60;

#[derive(Default)]
pub(crate) struct Sample {
    pub(crate) total_ticks: u64,
    pub(crate) idle_ticks: u64,
    disk_sectors: u64,
    pub(crate) net_bytes: (u64, u64),
}

struct Tm {
    w: slint::Weak<TaskManagerWindow>,
    config: Option<transom_config::Config>,
    last: Sample,
    proc_ticks: HashMap<i32, u64>,
    rows: Vec<(procs::Proc, f32, String, bool)>,
    selected: Option<i32>,
    service_sel: Option<usize>,
    services: Vec<Vec<String>>,
    startup: Vec<(String, bool)>,
    sort: i32,
    filter: String,
    cpu: Vec<f32>,
    mem: Vec<f32>,
    disk: Vec<f32>,
    net: Vec<f32>,
    timer: slint::Timer,
}

thread_local! {
    static S: RefCell<Option<Tm>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&mut Tm) + 'static) {
    S.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(t) = s.as_mut() {
                f(t);
            }
        }
    });
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    let w = TaskManagerWindow::new().map_err(|e| e.to_string())?;
    let config = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).ok().map(|l| l.config);
    S.with(|s| {
        *s.borrow_mut() = Some(Tm {
            w: w.as_weak(),
            config,
            last: Sample::default(),
            proc_ticks: HashMap::new(),
            rows: Vec::new(),
            selected: None,
            service_sel: None,
            services: Vec::new(),
            startup: Vec::new(),
            sort: 4,
            filter: String::new(),
            cpu: Vec::new(),
            mem: Vec::new(),
            disk: Vec::new(),
            net: Vec::new(),
            timer: slint::Timer::default(),
        })
    });
    w.on_choose(|i| with(move |t| t.choose(i as usize)));
    w.on_sort_by(|c| {
        with(move |t| {
            t.sort = c;
            t.show_procs();
        })
    });
    w.on_filter_changed(|f| {
        let f = f.to_string();
        with(move |t| {
            t.filter = f.to_lowercase();
            t.show_procs();
        })
    });
    w.on_end_task(|| with(|t| t.end_task()));
    w.on_service(|verb| {
        let verb = verb.to_string();
        with(move |t| t.service(&verb))
    });
    w.on_toggle_startup(|i| with(move |t| t.toggle_startup(i as usize)));
    w.on_dismiss(|| with(|t| t.w.upgrade().unwrap().set_message("".into())));
    with(|t| {
        t.tick();
        t.tick_lists();
        t.timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), || with(|t| t.tick()));
    });
    w.run().map_err(|e| e.to_string())
}

pub(crate) fn read_sample() -> Sample {
    let mut s = Sample::default();
    if let Ok(stat) = std::fs::read_to_string("/proc/stat") {
        if let Some(l) = stat.lines().next() {
            let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            s.total_ticks = v.iter().take(8).sum();
            s.idle_ticks = v.get(3).copied().unwrap_or(0) + v.get(4).copied().unwrap_or(0);
        }
    }
    if let Ok(d) = std::fs::read_to_string("/proc/diskstats") {
        for l in d.lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 10 || !whole_disk(f[2]) {
                continue;
            }
            s.disk_sectors += f[5].parse::<u64>().unwrap_or(0) + f[9].parse::<u64>().unwrap_or(0);
        }
    }
    if let Ok(n) = std::fs::read_to_string("/proc/net/dev") {
        for l in n.lines().skip(2) {
            let Some((name, rest)) = l.split_once(':') else { continue };
            if name.trim() == "lo" {
                continue;
            }
            let f: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            s.net_bytes.0 += f.first().copied().unwrap_or(0);
            s.net_bytes.1 += f.get(8).copied().unwrap_or(0);
        }
    }
    s
}

/// sda, vda, nvme0n1, mmcblk0: whole disks, not their partitions.
fn whole_disk(name: &str) -> bool {
    let b = name.as_bytes();
    (name.starts_with("sd") || name.starts_with("vd") || name.starts_with("hd")) && b.len() == 3
        || name.starts_with("nvme") && !name.contains('p')
        || name.starts_with("mmcblk") && !name.contains('p')
}

pub(crate) fn mem_info() -> (u64, u64) {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
    (get("MemTotal:"), get("MemAvailable:"))
}

fn push(v: &mut Vec<f32>, x: f32) {
    v.push(x.clamp(0.0, 1.0));
    if v.len() > HISTORY {
        v.remove(0);
    }
}

/// SVG path data for a graph: the line and the area under it.
fn paths(v: &[f32]) -> (String, String) {
    if v.is_empty() {
        return (String::new(), String::new());
    }
    let step = 100.0 / (HISTORY - 1) as f32;
    let x0 = 100.0 - step * (v.len() - 1) as f32;
    let mut line = String::new();
    for (i, y) in v.iter().enumerate() {
        let x = x0 + step * i as f32;
        line += &format!("{} {x:.2} {:.2} ", if i == 0 { "M" } else { "L" }, 100.0 - y * 100.0);
    }
    let fill = format!("{line}L 100 100 L {x0:.2} 100 Z");
    (line, fill)
}

fn rate(bytes_per_s: f64) -> String {
    format!("{}/s", crate::fsview::size_text(bytes_per_s as u64))
}

fn cpu_name() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = info.lines().find_map(|l| l.strip_prefix("model name")).and_then(|v| v.split_once(':')).map(|(_, v)| v.trim().to_string()).unwrap_or_else(|| "Processor".into());
    let n = info.lines().filter(|l| l.starts_with("processor")).count();
    format!("{model}, {n} logical processors")
}

impl Tm {
    fn win(&self) -> TaskManagerWindow {
        self.w.upgrade().expect("window")
    }

    /// Once a second: processes and graphs.
    fn tick(&mut self) {
        let s = read_sample();
        let dt = s.total_ticks.saturating_sub(self.last.total_ticks).max(1);
        let busy = 1.0 - s.idle_ticks.saturating_sub(self.last.idle_ticks) as f32 / dt as f32;
        let first = self.last.total_ticks == 0;
        let (total, avail) = mem_info();
        if !first {
            push(&mut self.cpu, busy);
            push(&mut self.mem, 1.0 - avail as f32 / total.max(1) as f32);
            let disk = s.disk_sectors.saturating_sub(self.last.disk_sectors) as f64 * 512.0;
            let net = (s.net_bytes.0 + s.net_bytes.1).saturating_sub(self.last.net_bytes.0 + self.last.net_bytes.1) as f64;
            // Scaled to 100 MB/s for disks and 10 MB/s for networks.
            push(&mut self.disk, (disk / 100e6) as f32);
            push(&mut self.net, (net / 10e6) as f32);
            let ticks_per_s = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
            let secs = dt as f64 / ticks_per_s / std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
            let cpu_name = cpu_name();
            let graphs = vec![
                self.graph("CPU", format!("{:.0}%", busy * 100.0), cpu_name, &self.cpu),
                self.graph("Memory", format!("{} / {}", crate::fsview::size_text(total - avail), crate::fsview::size_text(total)), format!("{} available", crate::fsview::size_text(avail)), &self.mem),
                self.graph("Disk", rate(disk / secs.max(0.001)), "Reading and writing, all disks".into(), &self.disk),
                self.graph("Network", rate(net / secs.max(0.001)), "Sending and receiving, all adapters".into(), &self.net),
            ];
            let w = self.win();
            w.set_graphs(crate::rows::update(w.get_graphs(), graphs, |a, b| a.title == b.title));
        }
        // Each process's share of the processor since the last look.
        let all = procs::all();
        let mut ticks = HashMap::new();
        let mut rows = Vec::new();
        for p in all {
            let before = self.proc_ticks.get(&p.pid).copied().unwrap_or(p.ticks);
            ticks.insert(p.pid, p.ticks);
            let cpu = if first { 0.0 } else { p.ticks.saturating_sub(before) as f32 / dt as f32 * 100.0 };
            let (origin, known) = self.config.as_ref().map_or(("".into(), true), |c| procs::origin(&p, c));
            rows.push((p, cpu, origin, !known));
        }
        self.proc_ticks = ticks;
        self.rows = rows;
        self.last = s;
        self.show_procs();
        let n = self.rows.len();
        let unknown = self.rows.iter().filter(|r| r.3).count();
        self.win().set_summary(format!("{n} processes, {:.0}% CPU, {:.0}% memory{}", busy * 100.0, (1.0 - avail as f32 / total.max(1) as f32) * 100.0, if unknown > 0 { format!(", {unknown} of unknown origin") } else { String::new() }).into());
        // Services and startup now and then (they change rarely).
        if self.cpu.len() % 5 == 0 {
            self.tick_lists();
        }
    }

    fn graph(&self, title: &str, value: String, detail: String, v: &[f32]) -> Graph {
        let (line, fill) = paths(v);
        Graph { title: title.into(), value: value.into(), detail: detail.into(), line: line.into(), fill: fill.into() }
    }

    fn show_procs(&mut self) {
        let mut rows: Vec<&(procs::Proc, f32, String, bool)> = self.rows.iter().filter(|r| !r.0.kthread).filter(|r| self.filter.is_empty() || r.0.comm.to_lowercase().contains(&self.filter) || r.0.cmd.to_lowercase().contains(&self.filter)).collect();
        match self.sort {
            0 => rows.sort_by(|a, b| name(&a.0).to_lowercase().cmp(&name(&b.0).to_lowercase())),
            1 => rows.sort_by_key(|r| r.0.pid),
            2 => rows.sort_by_key(|r| transom_config::user_name(r.0.uid)),
            3 => rows.sort_by(|a, b| a.2.cmp(&b.2)),
            5 => rows.sort_by(|a, b| b.0.rss.cmp(&a.0.rss)),
            _ => rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.rss.cmp(&a.0.rss))),
        }
        let model: Vec<ProcRow> = rows
            .iter()
            .map(|(p, cpu, origin, unknown)| ProcRow {
                name: name(p).into(),
                pid: p.pid,
                user: transom_config::user_name(p.uid).into(),
                origin: origin.clone().into(),
                cpu: format!("{cpu:.1}%").into(),
                memory: crate::fsview::size_text(p.rss).into(),
                selected: self.selected == Some(p.pid),
                unknown: *unknown,
            })
            .collect();
        let w = self.win();
        // Whatever moved: a click chooses the process that shows under it.
        w.set_procs(crate::rows::update(w.get_procs(), model, |_, _| true));
        w.set_sort(self.sort);
        w.set_has_selection(if w.get_tab() == 0 { self.selected.is_some() } else { self.service_sel.is_some() });
    }

    /// The services and startup items, from transom-init and system.ini.
    fn tick_lists(&mut self) {
        let list = procs::request("list").unwrap_or_default();
        self.services = list.lines().map(|l| l.split('\t').map(String::from).collect::<Vec<_>>()).filter(|f| f.len() >= 7).collect();
        let state = |name: &str| self.services.iter().find(|f| f[0] == name || f[0].starts_with(&format!("{name}@"))).map(|f| f[1].clone());
        let mut startup = Vec::new();
        let mut srows = Vec::new();
        if let Some(c) = &self.config {
            for (i, item) in c.startup.iter().enumerate() {
                let desc = c.service(&item.name).map(|s| s.description.clone()).unwrap_or_else(|| "built in".into());
                srows.push(ServiceRow {
                    name: item.name.clone().into(),
                    state: state(&item.name).unwrap_or_else(|| if item.enabled { "-".into() } else { "off".into() }).into(),
                    pid: "".into(),
                    detail: format!("{desc} ({}:{})", item.file, item.line).into(),
                    on: item.enabled,
                    selected: self.service_sel == Some(i) && self.win().get_tab() == 2,
                });
                startup.push((item.name.clone(), item.enabled));
            }
        }
        self.startup = startup;
        let services: Vec<ServiceRow> = self
            .services
            .iter()
            .enumerate()
            .map(|(i, f)| ServiceRow {
                name: f[0].clone().into(),
                state: f[1].clone().into(),
                pid: if f[2] == "-" { "".into() } else { f[2].clone().into() },
                detail: format!("{} restarts; {}", f[3], f[5]).into(),
                on: true,
                selected: self.service_sel == Some(i) && self.win().get_tab() == 3,
            })
            .collect();
        let w = self.win();
        w.set_startup(crate::rows::update(w.get_startup(), srows, |a, b| a.name == b.name));
        w.set_services(crate::rows::update(w.get_services(), services, |a, b| a.name == b.name));
    }

    fn choose(&mut self, i: usize) {
        let w = self.win();
        if w.get_tab() == 0 {
            let pid = slint::Model::row_data(&w.get_procs(), i).map(|r| r.pid);
            self.selected = pid;
            self.show_procs();
        } else {
            self.service_sel = Some(i);
            self.tick_lists();
            w.set_has_selection(true);
        }
    }

    /// Runs a `transom` command in the background (it may wait for the
    /// secure prompt) and shows what went wrong, if anything.
    fn run_transom(&self, args: Vec<String>) {
        let w = self.w.clone();
        std::thread::spawn(move || {
            let out = std::process::Command::new("transom").args(&args).stdin(std::process::Stdio::null()).output();
            let msg = match out {
                Ok(o) if o.status.success() => String::new(),
                Ok(o) => {
                    let e = String::from_utf8_lossy(&o.stderr).lines().filter(|l| !l.starts_with("Authorisation needed") && !l.starts_with("Approve or refuse")).collect::<Vec<_>>().join(" ");
                    if e.contains("cancelled") { String::new() } else { e }
                }
                Err(e) => e.to_string(),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = w.upgrade() {
                    if !msg.is_empty() {
                        w.set_message(msg.trim_start_matches("transom: ").to_string().into());
                    }
                }
                with(|t| {
                    t.tick_lists();
                    t.tick();
                });
            });
        });
    }

    fn end_task(&mut self) {
        let Some(pid) = self.selected else { return };
        let Some(p) = procs::read(pid) else { return };
        if p.uid == unsafe { libc::getuid() } {
            end(pid, 3000);
            self.selected = None;
            return;
        }
        // Someone else's (or the system's): authd asks first.
        self.run_transom(vec!["admin".into(), "end-process".into(), pid.to_string()]);
    }

    fn service(&mut self, verb: &str) {
        let Some(i) = self.service_sel else { return };
        let Some(name) = self.services.get(i).map(|f| f[0].clone()) else { return };
        self.run_transom(vec!["service".into(), verb.into(), name]);
    }

    fn toggle_startup(&mut self, i: usize) {
        let Some((name, on)) = self.startup.get(i).cloned() else { return };
        self.run_transom(vec!["admin".into(), "config".into(), "set".into(), "startup".into(), name, if on { "no".into() } else { "yes".into() }]);
        // system.ini changes: read it again afterwards.
        self.config = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).ok().map(|l| l.config);
    }
}

/// Ends one of this person's processes: asked to close first, and ended
/// outright if it hasn't within `wait` milliseconds (as authd does with
/// others'). By pidfd, so a later process with the same number is safe.
fn end(pid: i32, wait: i32) {
    std::thread::spawn(move || unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0) as i32;
        if fd < 0 {
            return;
        }
        let signal = |s: i32| libc::syscall(libc::SYS_pidfd_send_signal, fd, s, std::ptr::null::<libc::siginfo_t>(), 0);
        signal(libc::SIGTERM);
        let mut gone = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        if libc::poll(&mut gone, 1, wait) == 0 {
            signal(libc::SIGKILL);
        }
        libc::close(fd);
    });
}

/// A process's name for the table. Linux keeps only 15 characters of it
/// (`transom-composi`); the program's file name gives the rest.
fn name(p: &procs::Proc) -> String {
    if p.comm.len() == 15 {
        let argv0 = p.cmd.split_whitespace().next().unwrap_or("");
        let file = argv0.rsplit('/').next().unwrap_or(argv0);
        if file.starts_with(&p.comm) {
            return file.to_string();
        }
    }
    p.comm.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_what_will_not_close() {
        use std::io::BufRead;
        use std::os::unix::process::ExitStatusExt;
        let run = |script: &str| {
            let mut c = std::process::Command::new("sh").args(["-c", script]).stdout(std::process::Stdio::piped()).spawn().unwrap();
            let mut ready = String::new();
            std::io::BufReader::new(c.stdout.take().unwrap()).read_line(&mut ready).unwrap();
            end(c.id() as i32, 300);
            c.wait().unwrap().signal()
        };
        assert_eq!(run("trap '' TERM; echo ready; while :; do sleep 0.05; done 2>/dev/null"), Some(libc::SIGKILL));
        assert_eq!(run("echo ready; while :; do sleep 0.05; done 2>/dev/null"), Some(libc::SIGTERM));
    }

    fn proc(comm: &str, cmd: &str) -> procs::Proc {
        procs::Proc { pid: 1, ppid: 0, uid: 0, kthread: false, cgroup: String::new(), cmd: cmd.into(), comm: comm.into(), ticks: 0, rss: 0 }
    }

    #[test]
    fn long_names() {
        assert_eq!(name(&proc("transom-composi", "/usr/bin/transom-compositor --x")), "transom-compositor");
        assert_eq!(name(&proc("bash", "-bash")), "bash");
        // A command line that isn't the program's own name stays short.
        assert_eq!(name(&proc("abcdefghijklmno", "python3 x.py")), "abcdefghijklmno");
    }
}
