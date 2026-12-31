//! `transom-security` (docs/security.md): the ransomware tripwire's question
//! (`prompt ID PROGRAM COUNT EXAMPLES`, started by the desktop shell when
//! transom-guard has paused a bottle), and File history's Previous versions
//! of a file or folder (`versions PATH`, from File Explorer).

use crate::{TripwireWindow, VersionRow, VersionsWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// One request to transom-guard: its answer's lines.
pub fn guard(args: &[&str]) -> Result<Vec<String>, String> {
    let mut s = std::os::unix::net::UnixStream::connect(transom_config::guard::SOCKET).map_err(|e| format!("transom-guard isn't answering: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(120))).ok();
    s.write_all(format!("{}\n", args.join("\t")).as_bytes()).map_err(|e| e.to_string())?;
    let mut text = String::new();
    s.read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text.lines().take_while(|l| *l != ".").map(str::to_string).collect())
}

/// The answer's first line as a result.
fn result(lines: Result<Vec<String>, String>) -> Result<String, String> {
    let lines = lines?;
    let first = lines.first().cloned().unwrap_or_default();
    match first.strip_prefix("error ") {
        Some(e) => Err(e.to_string()),
        None => Ok(first.strip_prefix("ok ").unwrap_or(&first).to_string()),
    }
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["prompt", id, program, count, examples] => prompt(id, program, count, examples),
        ["versions", path] => versions(Path::new(path)),
        _ => Err("usage: transom-security prompt ID PROGRAM COUNT EXAMPLES | versions PATH".into()),
    }
}

/// Whether File history has made a copy yet, from transom-guard's status:
/// "backup", the drive chosen, whether it's plugged in, when the last was.
fn has_history(status: &[String]) -> bool {
    status.iter().map(|l| l.split('\t').collect::<Vec<_>>()).any(|f| f[0] == "backup" && f.get(1).is_some_and(|d| !d.is_empty()) && f.get(3).is_some_and(|t| t.parse::<u64>().is_ok_and(|t| t > 0)))
}

fn prompt(id: &str, program: &str, count: &str, examples: &str) -> Result<(), String> {
    let w = TripwireWindow::new().map_err(|e| e.to_string())?;
    let secs = transom_config::security().tripwire_seconds.as_secs();
    let ex: Vec<String> = examples.split('|').filter(|e| !e.is_empty()).map(|e| Path::new(e).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
    w.set_program(program.into());
    w.set_has_history(has_history(&guard(&["status"]).unwrap_or_default()));
    w.set_show_tip(transom_config::tips::should_show("tripwire"));
    w.on_tip_done(|off| if off { transom_config::tips::set_on(false) } else { transom_config::tips::dismiss("tripwire") });
    w.set_detail(format!("It changed, renamed or deleted {count} of your files within {secs} seconds{}. It has been paused.", if ex.is_empty() { String::new() } else { format!(", such as {}", ex.join(", ")) }).into());
    for (what, cb) in [("stop", 0), ("continue", 1), ("always", 2)] {
        let weak = w.as_weak();
        let id = id.to_string();
        let f = move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_busy(true);
            let weak = w.as_weak();
            let id = id.clone();
            std::thread::spawn(move || {
                let r = result(guard(&["answer", &id, what]));
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak.upgrade() else { return };
                    match r {
                        Ok(m) => {
                            w.set_note(m.into());
                            let weak = w.as_weak();
                            slint::Timer::single_shot(Duration::from_millis(1500), move || {
                                if let Some(w) = weak.upgrade() {
                                    let _ = w.hide();
                                }
                                let _ = slint::quit_event_loop();
                            });
                        }
                        Err(e) => {
                            w.set_note(e.into());
                            w.set_busy(false);
                        }
                    }
                });
            });
        };
        match cb {
            0 => w.on_stop(f),
            1 => w.on_carry_on(f),
            _ => w.on_always(f),
        }
    }
    // Answered elsewhere (Settings, transom security answer): the window goes.
    let weak = w.as_weak();
    let id_s = id.to_string();
    let poll = slint::Timer::default();
    poll.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
        let (weak, id_s) = (weak.clone(), id_s.clone());
        std::thread::spawn(move || {
            let Ok(lines) = guard(&["status"]) else { return };
            let open = lines.iter().any(|l| l.split('\t').nth(1) == Some(id_s.as_str()) && l.split('\t').nth(7) == Some("frozen"));
            if !open {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak.upgrade() {
                        if !w.get_busy() {
                            let _ = w.hide();
                            let _ = slint::quit_event_loop();
                        }
                    }
                });
            }
        });
    });
    w.run().map_err(|e| e.to_string())
}

thread_local! {
    static VERSIONS: std::cell::RefCell<Vec<Version>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct Version {
    stamp: String,
    time: u64,
    size: u64,
    folder: bool,
}

fn when(t: u64) -> String {
    let (y, m, d, h, mi, _, _) = crate::time::local(UNIX_EPOCH + Duration::from_secs(t));
    format!("{d} {} {y}, {h:02}:{mi:02}", &crate::time::MONTHS[m as usize - 1][..3])
}

/// "Report (5 Dec 2026 14.00).docx" beside "Report.docx".
pub fn beside(path: &Path, t: u64) -> PathBuf {
    let (y, m, d, h, mi, _, _) = crate::time::local(UNIX_EPOCH + Duration::from_secs(t));
    let tag = format!("{d} {} {y} {h:02}.{mi:02}", &crate::time::MONTHS[m as usize - 1][..3]);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = match path.extension() {
        Some(e) if !path.is_dir() => format!("{stem} ({tag}).{}", e.to_string_lossy()),
        _ => format!("{} ({tag})", path.file_name().unwrap_or_default().to_string_lossy()),
    };
    path.with_file_name(name)
}

fn versions(path: &Path) -> Result<(), String> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let w = VersionsWindow::new().map_err(|e| e.to_string())?;
    w.set_name(path.file_name().unwrap_or_default().to_string_lossy().into_owned().into());
    w.set_busy(true);
    w.set_note("Looking on the backup drive ...".into());
    let weak = w.as_weak();
    let p = path.to_string_lossy().into_owned();
    std::thread::spawn(move || {
        let r = guard(&["versions", &p]);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_busy(false);
            let lines = match r {
                Ok(l) => l,
                Err(e) => {
                    w.set_note(e.into());
                    return;
                }
            };
            let mut v = Vec::new();
            for l in &lines {
                let f: Vec<&str> = l.split('\t').collect();
                if let ["version", stamp, time, size, _mtime, kind] = f.as_slice() {
                    v.push(Version { stamp: stamp.to_string(), time: time.parse().unwrap_or(0), size: size.parse().unwrap_or(0), folder: *kind == "folder" });
                } else if let Some(e) = l.strip_prefix("error ") {
                    w.set_note(e.into());
                    return;
                }
            }
            let rows: Vec<VersionRow> = v.iter().map(|x| VersionRow { when: when(x.time).into(), detail: if x.folder { "Folder".into() } else { format!("{} KB", x.size.div_ceil(1024)).into() } }).collect();
            w.set_note(if rows.is_empty() { "No copies of it are in File history.".into() } else { "".into() });
            w.set_versions(ModelRc::new(VecModel::from(rows)));
            VERSIONS.with(|l| *l.borrow_mut() = v);
        });
    });
    for beside_it in [false, true] {
        let weak = w.as_weak();
        let path = path.clone();
        let f = move |i: i32| {
            let Some(w) = weak.upgrade() else { return };
            let Some((stamp, time)) = VERSIONS.with(|l| l.borrow().get(i as usize).map(|v| (v.stamp.clone(), v.time))) else { return };
            let dest = if beside_it { beside(&path, time) } else { path.clone() };
            w.set_busy(true);
            let weak = w.as_weak();
            let (p, d) = (path.to_string_lossy().into_owned(), dest.to_string_lossy().into_owned());
            std::thread::spawn(move || {
                let r = result(guard(&["restore", &stamp, &p, &d]));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak.upgrade() {
                        w.set_busy(false);
                        w.set_note(match r {
                            Ok(m) => m,
                            Err(e) => format!("Not restored: {e}"),
                        }.into());
                    }
                });
            });
        };
        if beside_it { w.on_restore_beside(f) } else { w.on_restore(f) }
    }
    w.run().map_err(|e| e.to_string())
}
