//! cgroup v2: one folder per resource group, one per running service inside it.
//!
//!   /sys/fs/cgroup/<group>/<unit>     e.g. /sys/fs/cgroup/system/udevd
//!   /sys/fs/cgroup/init               short-lived helpers run by transom-init
//!
//! Process 1 itself and kernel threads stay in the root.

use crate::sys;
use std::fs;
use std::path::{Path, PathBuf};
use transom_config::{CGROUP_ROOT, Group, INIT_GROUP, Service};

const CONTROLLERS: &str = "+cpu +io +memory +pids";

pub fn mount() -> Result<(), String> {
    sys::ensure_mount(
        "cgroup2",
        CGROUP_ROOT,
        "cgroup2",
        libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
        Some("nsdelegate,memory_recursiveprot"),
    )
}

fn write(path: &Path, value: &str) -> Result<(), String> {
    fs::write(path, value).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes a setting if it is given; a controller the kernel lacks is reported.
fn set(dir: &Path, file: &str, value: Option<u64>, warnings: &mut Vec<String>) {
    if let Some(v) = value {
        let v = if file == "io.weight" { format!("default {v}") } else { v.to_string() };
        if let Err(e) = write(&dir.join(file), &v) {
            warnings.push(e);
        }
    }
}

/// Creates the resource groups and applies their weights and limits.
pub fn setup(groups: &[Group]) -> Vec<String> {
    let root = Path::new(CGROUP_ROOT);
    let mut warnings = Vec::new();
    if let Err(e) = write(&root.join("cgroup.subtree_control"), CONTROLLERS) {
        warnings.push(e);
    }
    let _ = fs::create_dir_all(root.join(INIT_GROUP));
    for g in groups {
        let dir = root.join(&g.name);
        if let Err(e) = fs::create_dir_all(&dir) {
            warnings.push(format!("{}: {e}", dir.display()));
            continue;
        }
        if let Err(e) = write(&dir.join("cgroup.subtree_control"), CONTROLLERS) {
            warnings.push(e);
        }
        set(&dir, "cpu.weight", g.cpu_weight, &mut warnings);
        set(&dir, "io.weight", g.io_weight, &mut warnings);
        set(&dir, "memory.high", g.memory_high, &mut warnings);
        set(&dir, "memory.max", g.memory_max, &mut warnings);
    }
    warnings
}

pub fn unit_dir(group: &str, unit: &str) -> PathBuf {
    Path::new(CGROUP_ROOT).join(group).join(unit)
}

/// Creates (or reuses) a service's cgroup and applies its limits.
pub fn prepare(svc: &Service, unit: &str) -> Result<(PathBuf, Vec<String>), String> {
    let dir = unit_dir(&svc.group, unit);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut warnings = Vec::new();
    reset(&dir, &mut warnings);
    set(&dir, "cpu.weight", svc.cpu_weight, &mut warnings);
    set(&dir, "memory.max", svc.memory_max, &mut warnings);
    set(&dir, "pids.max", svc.tasks_max, &mut warnings);
    Ok((dir, warnings))
}

/// What a service's last run left in its cgroup goes, so the new run can
/// be put in it: empty cgroups inside it (a console's `login` leaf and
/// sign-in session, transom_config::session), and the controllers it
/// handed to them. cgroup v2 refuses a process in a cgroup that hands
/// controllers on ("Device or resource busy").
fn reset(dir: &Path, warnings: &mut Vec<String>) {
    fn remove_empty(d: &Path) {
        if let Ok(rd) = fs::read_dir(d) {
            for e in rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
                remove_empty(&e.path());
                let _ = fs::remove_dir(e.path());
            }
        }
    }
    let handed = fs::read_to_string(dir.join("cgroup.subtree_control")).unwrap_or_default();
    if handed.trim().is_empty() {
        return;
    }
    remove_empty(dir);
    let off: Vec<String> = handed.split_whitespace().map(|c| format!("-{c}")).collect();
    if let Err(e) = write(&dir.join("cgroup.subtree_control"), &off.join(" ")) {
        warnings.push(format!("{e} (something is still running in it)"));
    }
}

pub fn procs(dir: &Path) -> Vec<i32> {
    fs::read_to_string(dir.join("cgroup.procs"))
        .map(|t| t.lines().filter_map(|l| l.trim().parse().ok()).collect())
        .unwrap_or_default()
}

pub fn is_empty(dir: &Path) -> bool {
    match fs::read_to_string(dir.join("cgroup.events")) {
        Ok(t) => t.lines().any(|l| l == "populated 0"),
        Err(_) => true,
    }
}

/// Signals every process in the cgroup and in the cgroups inside it (such
/// as a console's sign-in session).
pub fn signal_all(dir: &Path, sig: libc::c_int) {
    for pid in procs(dir) {
        sys::kill(pid, sig);
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                signal_all(&e.path(), sig);
            }
        }
    }
}

/// Kills every process in the cgroup at once (cgroup.kill), including any
/// that are forking at that moment.
pub fn kill_all(dir: &Path) {
    if write(&dir.join("cgroup.kill"), "1").is_err() {
        signal_all(dir, libc::SIGKILL);
    }
}
