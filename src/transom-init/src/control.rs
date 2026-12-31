//! The control socket (/run/transom/init.sock). Anyone may ask for `list`
//! and `status`; everything else is for root only, which in practice means
//! transom-authd, after it has authorised the request.
//!
//! The client sends one request line and reads the reply until the socket
//! closes. The first reply line is `ok` or `error: <message>`; any further
//! lines are tab-separated data:
//!
//!   list                      every unit: name, state, pid, restarts,
//!                             started (Unix time), detail, source file:line
//!   status <service>          the same for one service's units
//!   start|stop|restart <service>
//!   try-restart <service>    restart only if it is running
//!   devices-changed          start the startup items that waited for a
//!                            device (see `needs`) and now have it (udev rules)
//!   poweroff | reboot

use crate::{Action, Init, State};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::{Duration, UNIX_EPOCH};

pub fn handle(init: &mut Init, stream: UnixStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    // One short line, read within a second in all: process 1 waits for it,
    // so a client trickling a byte at a time (or never ending its line)
    // must not hold it, or nothing is reaped or restarted and the power
    // button is ignored.
    let Some(line) = transom_config::proto::read_line_within(&stream, 512, Duration::from_secs(1)) else { return };
    let uid = transom_config::proto::peer(&stream).map(|(u, _)| u).unwrap_or(u32::MAX);
    let verb = line.split_whitespace().next().unwrap_or("");
    let reply = if uid != 0 && !matches!(verb, "list" | "status") {
        init.log(&format!("control: '{}' from uid {uid} refused (changes go through transom-authd)", line.trim()));
        "error: this needs authorisation; use 'transom service ...' or 'transom admin ...', which ask for a password\n".to_string()
    } else {
        answer(init, line.trim())
    };
    let mut w = &stream;
    let _ = w.write_all(reply.as_bytes());
}

fn unit_line(init: &Init, i: usize) -> String {
    let u = &init.units[i];
    let since = u.since.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}:{}\n",
        u.name,
        u.state.word(),
        u.pid.map_or("-".to_string(), |p| p.to_string()),
        u.restarts,
        since,
        u.detail.replace(['\t', '\n'], " "),
        u.svc.file,
        u.svc.line
    )
}

fn matching(init: &Init, service: &str) -> Vec<usize> {
    (0..init.units.len())
        .filter(|&i| {
            let n = &init.units[i].name;
            n == service || n.split_once('@').is_some_and(|(s, _)| s == service)
        })
        .collect()
}

/// A service and its parts (part_of), which stop with it.
fn with_parts(init: &Init, service: &str) -> Vec<String> {
    let mut names = vec![service.to_string()];
    names.extend(init.config.services.iter().filter(|p| p.part_of.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(service))).map(|p| p.name.clone()));
    names
}

fn answer(init: &mut Init, request: &str) -> String {
    let (verb, arg) = request.split_once(' ').map_or((request, ""), |(v, a)| (v, a.trim()));
    match verb {
        "list" => {
            let mut s = String::from("ok\n");
            for i in 0..init.units.len() {
                s.push_str(&unit_line(init, i));
            }
            // (One that ran already has its own line above.)
            for name in init.waiting.iter().filter(|n| !init.units.iter().any(|u| &u.name == *n)) {
                if let Some(svc) = init.config.service(name) {
                    s.push_str(&format!("{name}\tno-device\t-\t0\t0\tstarts when {} appears\t{}:{}\n", svc.needs.as_deref().unwrap_or(""), svc.file, svc.line));
                }
            }
            s
        }
        "devices-changed" => {
            let ready: Vec<String> = init.waiting.iter().filter(|n| init.config.service(n).is_some_and(|s| s.device_present())).cloned().collect();
            for name in ready {
                init.waiting.retain(|n| *n != name);
                if let Some(svc) = init.config.service(&name).cloned() {
                    init.log(&format!("{name}: its device has appeared; starting it"));
                    init.start_service(&svc);
                }
            }
            "ok\n".into()
        }
        "status" | "start" | "stop" | "restart" | "try-restart" => {
            let Some(svc) = init.config.service(arg).cloned() else {
                return format!("error: there is no service '{arg}' in the settings\n");
            };
            match verb {
                "start" => {
                    init.log(&format!("start {} requested", svc.name));
                    init.start_service(&svc);
                }
                "stop" => {
                    init.log(&format!("stop {} requested", svc.name));
                    for name in with_parts(init, &svc.name) {
                        for i in matching(init, &name) {
                            init.stop_unit(i);
                        }
                    }
                    // Reply once it has really stopped, so the next command can rely on it.
                    for name in with_parts(init, &svc.name) {
                        wait_stopped(init, &name);
                    }
                }
                "try-restart" if !matching(init, &svc.name).iter().any(|&i| matches!(init.units[i].state, State::Running | State::Starting)) => {
                    init.log(&format!("try-restart {}: not running, nothing to do", svc.name));
                }
                "restart" | "try-restart" => {
                    init.log(&format!("restart {} requested", svc.name));
                    // Stop now; the start happens once the old processes are gone,
                    // so the two never overlap.
                    for name in with_parts(init, &svc.name) {
                        for i in matching(init, &name) {
                            init.stop_unit(i);
                        }
                    }
                    for name in with_parts(init, &svc.name) {
                        wait_stopped(init, &name);
                    }
                    init.start_service(&svc);
                }
                _ => {}
            }
            let mut s = String::from("ok\n");
            for i in matching(init, &svc.name) {
                s.push_str(&unit_line(init, i));
            }
            s
        }
        "poweroff" => {
            init.begin_shutdown(Action::Poweroff);
            "ok\n".into()
        }
        "reboot" => {
            init.begin_shutdown(Action::Reboot);
            "ok\n".into()
        }
        _ => format!("error: unknown request '{verb}'\n"),
    }
}

/// Waits (up to the stop timeout) for a service's units to stop, reaping as it goes.
fn wait_stopped(init: &mut Init, service: &str) {
    let until = std::time::Instant::now() + init.config.service(service).map_or(Duration::from_secs(10), |s| s.stop_timeout);
    loop {
        init.reap_now();
        let idx = matching(init, service);
        if idx.iter().all(|&i| init.units[i].state != State::Stopping) || std::time::Instant::now() >= until {
            for i in idx {
                if init.units[i].state == State::Stopping {
                    init.force_stop(i);
                }
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
