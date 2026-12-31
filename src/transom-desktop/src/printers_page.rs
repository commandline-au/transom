//! Settings' Printers page (docs/hardware.md, Printing): the printers CUPS
//! knows, added ones and ones found on the network, each with its state,
//! queue and actions. Printing a test page and cancelling one's own jobs
//! are the person's own; adding, removing, the default, pausing and
//! cancelling someone else's job go through transom-authd (asked on the
//! secure prompt), which runs CUPS's tools as root. There is no CUPS web
//! interface.

use crate::{JobRow, PrinterRow, SettingsWindow};
use slint::{ComponentHandle, Model, SharedString};
use std::cell::RefCell;
use std::collections::BTreeSet;
use transom_config::printers::{self, Job, Printer, State};

struct Page {
    list: Vec<(Printer, Vec<Job>)>,
    /// Printers whose queue is shown (by name).
    queues: BTreeSet<String>,
    /// A look in progress (not started again until it ends).
    looking: bool,
    /// An authd request in progress.
    busy: bool,
}

thread_local! {
    static P: RefCell<Page> = const { RefCell::new(Page { list: Vec::new(), queues: BTreeSet::new(), looking: false, busy: false }) };
    static TIMER: slint::Timer = slint::Timer::default();
}

fn me() -> String {
    transom_config::user_name(unsafe { libc::getuid() })
}

fn fill(w: &SettingsWindow) {
    let me = me();
    P.with(|p| {
        let p = p.borrow();
        let shown = w.get_printers();
        let rows: Vec<PrinterRow> = p
            .list
            .iter()
            .map(|(pr, jobs)| {
                let mut detail: Vec<String> = Vec::new();
                if !pr.info.is_empty() && pr.info != pr.name {
                    detail.push(pr.info.clone());
                }
                if !pr.location.is_empty() {
                    detail.push(format!("Location: {}", pr.location));
                }
                if !pr.uri.is_empty() {
                    detail.push(pr.address());
                }
                let job_rows: Vec<JobRow> = jobs
                    .iter()
                    .map(|j| JobRow {
                        id: j.id as i32,
                        title: j.title.clone().into(),
                        owner: j.owner.clone().into(),
                        size: j.size.clone().into(),
                        rank: (if j.rank == "active" { "printing".to_string() } else { format!("{} in the queue", j.rank) }).into(),
                        mine: j.owner == me,
                    })
                    .collect();
                let before = shown.iter().find(|r| r.name == pr.name.as_str()).map(|r| r.jobs).unwrap_or_default();
                PrinterRow {
                    name: pr.name.clone().into(),
                    status: pr.status().into(),
                    problem: printers::problems(&pr.reasons).is_some(),
                    detail: detail.join(" · ").into(),
                    is_default: pr.default,
                    added: pr.added,
                    paused: pr.state == State::Paused,
                    showing_queue: p.queues.contains(&pr.name),
                    jobs: crate::rows::update(before, job_rows, |a, b| a.id == b.id),
                }
            })
            .collect();
        w.set_printers(crate::rows::update(shown, rows, |a, b| a.name == b.name));
        w.set_printers_busy(p.busy || (p.looking && p.list.is_empty()));
    });
}

/// Reads the printers and their queues again (in the background).
fn look(w: &SettingsWindow) {
    let started = P.with(|p| {
        let mut p = p.borrow_mut();
        if p.looking {
            return false;
        }
        p.looking = true;
        true
    });
    if !started {
        return;
    }
    P.with(|p| {
        let p = p.borrow();
        w.set_printers_busy(p.busy || p.list.is_empty());
    });
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let list: Vec<(Printer, Vec<Job>)> = printers::list()
            .into_iter()
            .map(|p| {
                // Only CUPS's own queues have jobs (a found printer gets one
                // while it is printed to).
                let jobs = if p.state != State::Found { printers::jobs(&p.name) } else { Vec::new() };
                (p, jobs)
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            P.with(|p| {
                let mut p = p.borrow_mut();
                p.looking = false;
                p.list = list;
            });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
    });
}

fn printer(i: i32) -> Option<Printer> {
    P.with(|p| p.borrow().list.get(i as usize).map(|(p, _)| p.clone()))
}

/// A change through authd (asked on the secure prompt), then a fresh look.
fn change(w: &SettingsWindow, doing: String, fields: Vec<String>) {
    P.with(|p| p.borrow_mut().busy = true);
    w.set_printers_note(doing.into());
    fill(w);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let f: Vec<&str> = fields.iter().map(String::as_str).collect();
        let r = crate::installer::request(&f);
        let _ = slint::invoke_from_event_loop(move || {
            P.with(|p| p.borrow_mut().busy = false);
            let Some(w) = weak.upgrade() else { return };
            match r {
                Ok(text) => w.set_printers_note(text.lines().last().unwrap_or("Done.").to_string().into()),
                Err(e) if e.contains("cancelled") => w.set_printers_note("Not changed (cancelled).".into()),
                Err(e) if e.contains("refused") || e.contains("Not authorised") => w.set_printers_note(format!("Not changed: {e}").into()),
                Err(e) => {
                    w.set_printers_note(SharedString::new());
                    w.set_message(format!("Not changed: {e}").into());
                }
            }
            look(&w);
        });
    });
}

/// One of the person's own commands (printing, cancelling their job).
fn own(w: &SettingsWindow, prog: &'static str, args: Vec<String>, done: String, failed: String) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let out = std::process::Command::new(prog).args(&args).env("LC_ALL", "C").output();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            match out {
                Ok(o) if o.status.success() => w.set_printers_note(done.into()),
                Ok(o) => {
                    let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    w.set_printers_note(SharedString::new());
                    w.set_message(format!("{failed}: {}", if e.is_empty() { format!("{prog} ended with {}", o.status) } else { e }).into());
                }
                Err(e) => w.set_message(format!("{failed}: {prog}: {e}").into()),
            }
            look(&w);
        });
    });
}

/// The fields of an add request for a found printer: its own name,
/// description and location kept.
fn add_fields(p: &Printer, default: bool) -> Vec<String> {
    vec!["printer-add".into(), p.name.clone(), p.uri.clone(), if default { "default".into() } else { "no".into() }, p.info.clone(), p.location.clone()]
}

pub fn init(w: &SettingsWindow, page: i32) {
    w.set_printers_page(page);
    let weak = w.as_weak();
    w.on_printers_refresh(move || {
        if let Some(w) = weak.upgrade() {
            w.set_printers_note(SharedString::new());
            look(&w);
        }
    });
    let weak = w.as_weak();
    w.on_printer_add(move |i| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        change(&w, format!("Adding {} (it is asked what it can do; this can take a minute) ...", p.name), add_fields(&p, false));
    });
    let weak = w.as_weak();
    w.on_printer_default(move |i| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        // A found printer is added as the default (one approval).
        if p.added {
            change(&w, format!("Making {} the default ...", p.name), vec!["printer-default".into(), p.name.clone()]);
        } else {
            change(&w, format!("Adding {} as the default printer ...", p.name), add_fields(&p, true));
        }
    });
    let weak = w.as_weak();
    w.on_printer_pause(move |i, pause| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        let verb = if pause { "printer-pause" } else { "printer-resume" };
        change(&w, format!("{} {} ...", if pause { "Pausing" } else { "Resuming" }, p.name), vec![verb.into(), p.name.clone()]);
    });
    let weak = w.as_weak();
    w.on_printer_remove(move |i| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        change(&w, format!("Removing {} ...", p.name), vec!["printer-remove".into(), p.name.clone()]);
    });
    let weak = w.as_weak();
    w.on_printer_test(move |i| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        w.set_printers_note(format!("Sending a test page to {} ...", p.name).into());
        P.with(|pg| pg.borrow_mut().queues.insert(p.name.clone()));
        fill(&w);
        own(&w, "/usr/bin/lp", vec!["-d".into(), p.name.clone(), "-t".into(), "Test page".into(), printers::TEST_PAGE.into()], format!("Sent a test page to {}.", p.name), format!("The test page wasn't sent to {}", p.name));
    });
    let weak = w.as_weak();
    w.on_printer_queue(move |i| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        P.with(|pg| {
            let mut pg = pg.borrow_mut();
            if !pg.queues.remove(&p.name) {
                pg.queues.insert(p.name.clone());
            }
        });
        fill(&w);
        look(&w);
    });
    let weak = w.as_weak();
    w.on_job_cancel(move |i, id| {
        let (Some(w), Some(p)) = (weak.upgrade(), printer(i)) else { return };
        let job = format!("{}-{id}", p.name);
        let mine = P.with(|pg| pg.borrow().list.get(i as usize).and_then(|(_, jobs)| jobs.iter().find(|j| j.id == id as u32).map(|j| j.owner == me())).unwrap_or(false));
        if mine {
            own(&w, "/usr/bin/cancel", vec![job.clone()], format!("Cancelled {job}."), format!("{job} wasn't cancelled"));
        } else {
            // Someone else's job: an administrator's.
            change(&w, format!("Cancelling {job} ..."), vec!["printer-cancel".into(), job]);
        }
    });
    let weak = w.as_weak();
    w.on_printer_add_address(move || {
        let Some(w) = weak.upgrade() else { return };
        let uri = match printers::device_uri(&w.get_printer_address()) {
            Ok(u) => u,
            Err(e) => return w.set_message(format!("{e}.").into()),
        };
        let typed = w.get_printer_new_name().trim().to_string();
        let name = if typed.is_empty() { printers::name_for_uri(&uri) } else { typed };
        if !printers::valid_name(&name) {
            return w.set_message("A printer's name may have letters, digits, '_', '-' and '.' (no spaces), up to 64.".into());
        }
        let default = w.get_printer_new_default();
        w.set_printer_address(SharedString::new());
        w.set_printer_new_name(SharedString::new());
        w.set_printer_new_default(false);
        change(&w, format!("Adding {name} ({uri}) ..."), vec!["printer-add".into(), name, uri, if default { "default".into() } else { "no".into() }]);
    });
}

/// The page is shown: a look now, and every few seconds while it stays
/// (states and queues change as jobs print).
pub fn shown(w: &SettingsWindow, on: bool) {
    if !on {
        TIMER.with(|t| t.stop());
        return;
    }
    look(w);
    let weak = w.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(4), move || {
            if let Some(w) = weak.upgrade() {
                look(&w);
            }
        })
    });
}
