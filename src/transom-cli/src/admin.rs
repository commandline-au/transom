//! Asking transom-authd for system changes: the conversation, the prompts on
//! this terminal, and relaying an administrator shell.

use std::io::{BufReader, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use transom_config::{proto, term};

fn connect() -> Result<UnixStream, String> {
    UnixStream::connect(proto::SOCKET).map_err(|e| format!("cannot reach the authorisation service (transom-authd): {e}"))
}

/// A note to authd's log that needs no answer (a script's run, R13).
pub fn tell(fields: &[&str]) -> Result<(), String> {
    let conn = connect()?;
    proto::send(&conn, fields).map_err(|e| e.to_string())
}

/// One message to authd that needs no prompt (a person's own network
/// drive); its answer's second field, or the error.
pub fn ask_plain(fields: &[&str]) -> Result<String, String> {
    let conn = connect()?;
    proto::send(&conn, fields).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") => Ok(reply.get(1).cloned().unwrap_or_default()),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "refused".into())),
    }
}

/// Sends a request and runs the prompt it needs. Returns authd's text on success.
pub fn authorise(fields: &[&str]) -> Result<String, String> {
    let conn = connect()?;
    let mut msg = vec!["request"];
    msg.extend_from_slice(fields);
    proto::send(&conn, &msg).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(conn.try_clone().map_err(|e| e.to_string())?);
    let first = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    if first[0] == "error" {
        return Err(first.get(1).cloned().unwrap_or_default());
    }
    if first[0] != "prompt" || first.len() < 3 {
        return Err(format!("unexpected reply: {}", first.join(" ")));
    }
    let (kind, what) = (first[1].as_str(), first[2].as_str());
    if kind == "secure" {
        // The desktop asks on screen; this only waits for the outcome.
        eprintln!("Authorisation needed: {what}\nApprove or refuse it on the screen.");
        if fields.first() == Some(&"shell") {
            return shell_reply(&conn, &mut r)?.ok_or_else(|| "refused".to_string());
        }
        if matches!(fields.first(), Some(&"hardware-report" | &"problem-report")) {
            return report_reply(&conn)?.ok_or_else(|| "refused".to_string());
        }
        let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
        return match ans[0].as_str() {
            "ok" => Ok(ans.get(1).cloned().unwrap_or_default()),
            _ => Err(ans.get(1).cloned().unwrap_or_default()),
        };
    }
    if kind != "none" {
        let tty = term::open_tty().map_err(|e| format!("this needs a password, but there is no terminal to ask on: {e}"))?;
        let mut t = &tty;
        let _ = writeln!(t, "Authorisation needed: {what}");
        loop {
            let (who, pw) = match kind {
                "live" => {
                    let _ = writeln!(t, "Live session: no password needed.");
                    match term::prompt(&tty, "Press Enter to approve, or Ctrl-C to cancel. ", true).map_err(|e| e.to_string())? {
                        Some(_) => (String::new(), String::new()),
                        None => return cancel(&conn),
                    }
                }
                "self" => {
                    let me = first.get(3).cloned().unwrap_or_default();
                    match term::prompt(&tty, &format!("Password for {me}: "), false).map_err(|e| e.to_string())? {
                        Some(pw) => (me, pw),
                        None => return cancel(&conn),
                    }
                }
                _ => {
                    let _ = writeln!(t, "This needs an administrator.");
                    let Some(who) = term::prompt(&tty, "Administrator: ", true).map_err(|e| e.to_string())? else { return cancel(&conn) };
                    let Some(pw) = term::prompt(&tty, &format!("Password for {}: ", who.trim()), false).map_err(|e| e.to_string())? else { return cancel(&conn) };
                    (who, pw)
                }
            };
            proto::send(&conn, &["approve", &who, &pw]).map_err(|e| e.to_string())?;
            if fields.first() == Some(&"shell") {
                match shell_reply(&conn, &mut r)? {
                    Some(text) => return Ok(text),
                    None => continue,
                }
            }
            if matches!(fields.first(), Some(&"hardware-report" | &"problem-report")) {
                match report_reply(&conn)? {
                    Some(text) => return Ok(text),
                    None => continue,
                }
            }
            let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
            match ans[0].as_str() {
                "refused" => {
                    let _ = writeln!(t, "{}", ans.get(1).map_or("Refused.", String::as_str));
                }
                "ok" => return Ok(ans.get(1).cloned().unwrap_or_default()),
                _ => return Err(ans.get(1).cloned().unwrap_or_default()),
            }
        }
    }
    proto::send(&conn, &["approve", "", ""]).map_err(|e| e.to_string())?;
    if fields.first() == Some(&"shell") {
        return shell_reply(&conn, &mut r)?.ok_or_else(|| "refused".to_string());
    }
    if matches!(fields.first(), Some(&"hardware-report" | &"problem-report")) {
        return report_reply(&conn)?.ok_or_else(|| "refused".to_string());
    }
    let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    match ans[0].as_str() {
        "ok" => Ok(ans.get(1).cloned().unwrap_or_default()),
        _ => Err(ans.get(1).cloned().unwrap_or_default()),
    }
}

fn cancel(conn: &UnixStream) -> Result<String, String> {
    let _ = proto::send(conn, &["cancel"]);
    Err("cancelled".into())
}

/// Reads authd's answer to an approved hardware report: the report, in a
/// file it hands over (read straight from the socket, as the shell's
/// terminal is). None = refused, ask again.
fn report_reply(conn: &UnixStream) -> Result<Option<String>, String> {
    let (msg, fd) = proto::recv_with_fd(conn).map_err(|e| e.to_string())?;
    match (msg.first().map(String::as_str), fd) {
        (Some("report"), Some(fd)) => {
            let mut text = String::new();
            std::fs::File::from(fd).read_to_string(&mut text).map_err(|e| format!("reading the report: {e}"))?;
            Ok(Some(text))
        }
        (Some("refused"), _) => {
            eprintln!("{}", msg.get(1).map_or("Refused.", String::as_str));
            Ok(None)
        }
        _ => Err(msg.get(1).cloned().unwrap_or_else(|| "no report received".into())),
    }
}

/// Reads authd's answer to an approved shell request. The `pty` message
/// carries the terminal's descriptor, so it is read straight from the socket
/// (a buffered read would lose the descriptor). None = refused, ask again.
fn shell_reply(conn: &UnixStream, r: &mut BufReader<UnixStream>) -> Result<Option<String>, String> {
    let (msg, fd) = proto::recv_with_fd(conn).map_err(|e| e.to_string())?;
    match (msg.first().map(String::as_str), fd) {
        (Some("pty"), Some(master)) => {
            println!("Administrator shell: everything here runs as root. 'exit' closes it.");
            pump(&master, conn.as_raw_fd())?;
            let mut rest = String::new();
            let _ = r.read_to_string(&mut rest);
            let closed: Vec<String> = rest.lines().next().map(|l| l.split('\t').map(proto::decode).collect()).unwrap_or_default();
            Ok(Some(closed.get(1).cloned().unwrap_or_else(|| "administrator shell closed".into())))
        }
        (Some("refused"), _) => {
            eprintln!("{}", msg.get(1).map_or("Refused.", String::as_str));
            Ok(None)
        }
        _ => Err(msg.get(1).cloned().unwrap_or_else(|| "no terminal received".into())),
    }
}

/// Copies keyboard to the shell and the shell's output to the screen, keeping
/// the window size in step, until the shell's side closes.
fn pump(master: &OwnedFd, authd: std::os::fd::RawFd) -> Result<(), String> {
    let stdin = 0;
    let m = master.as_raw_fd();
    if let Some((rows, cols)) = term::size(stdin) {
        term::set_size(m, rows, cols);
    }
    let _raw = term::raw(stdin).ok();
    // SIGWINCH arrives through a signalfd so the size can follow the window.
    let sfd = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGWINCH);
        libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK)
    };
    let mut buf = [0u8; 8192];
    let mut out = std::io::stdout();
    loop {
        let mut fds = [
            libc::pollfd { fd: stdin, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: m, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: sfd, events: libc::POLLIN, revents: 0 },
            // authd writes (or closes) once the shell has ended, even if a
            // program the shell left running still holds the terminal open.
            libc::pollfd { fd: authd, events: libc::POLLIN, revents: 0 },
        ];
        if unsafe { libc::poll(fds.as_mut_ptr(), 4, -1) } < 0 {
            continue;
        }
        if fds[3].revents != 0 {
            // Show what the shell wrote last, then stop. Non-blocking: a
            // program still holding the terminal may never write again.
            unsafe { libc::fcntl(m, libc::F_SETFL, libc::fcntl(m, libc::F_GETFL) | libc::O_NONBLOCK) };
            loop {
                let n = unsafe { libc::read(m, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
                let _ = out.write_all(&buf[..n as usize]);
            }
            let _ = out.flush();
            break;
        }
        if fds[2].revents != 0 {
            let mut info = [0u8; 128];
            unsafe { libc::read(sfd, info.as_mut_ptr().cast(), info.len()) };
            if let Some((rows, cols)) = term::size(stdin) {
                term::set_size(m, rows, cols);
            }
        }
        if fds[1].revents != 0 {
            let n = unsafe { libc::read(m, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            let _ = out.write_all(&buf[..n as usize]);
            let _ = out.flush();
        }
        if fds[0].revents & libc::POLLIN != 0 {
            let n = unsafe { libc::read(stdin, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            unsafe { libc::write(m, buf.as_ptr().cast(), n as usize) };
        } else if fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            break;
        }
    }
    if sfd >= 0 {
        unsafe { libc::close(sfd) };
    }
    Ok(())
}

/// Changes your own password: current one, then the new one twice.
pub fn change_own_password() -> Result<(), String> {
    let tty = term::open_tty().map_err(|e| format!("no terminal: {e}"))?;
    let current = term::prompt(&tty, "Current password: ", false).map_err(|e| e.to_string())?.ok_or("cancelled")?;
    let new = new_password(&tty)?;
    let conn = connect()?;
    proto::send(&conn, &["password", &current, &new]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    match ans[0].as_str() {
        "ok" => {
            println!("Password changed.");
            Ok(())
        }
        _ => Err(ans.get(1).cloned().unwrap_or_default()),
    }
}

fn ask(fields: &[&str]) -> Result<(String, String), String> {
    let conn = connect()?;
    proto::send(&conn, fields).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    let text = ans.get(1).cloned().unwrap_or_default();
    if ans[0] == "ok" { Ok((ans[0].clone(), text)) } else { Err(text) }
}

/// `transom sharing`: whether your folder is shared (File sharing role).
pub fn sharing_status() -> Result<(), String> {
    let (_, state) = ask(&["sharing-status"])?;
    let role = transom_config::Config::load(std::path::Path::new(transom_config::DEFAULTS), Some(std::path::Path::new(transom_config::OVERRIDES)))
        .map(|l| (l.config.starts("files").is_some(), transom_config::generate::network_name(&l.config), l.config.files.public))
        .ok();
    match role {
        Some((true, name, public)) => {
            println!("File sharing is on: this computer is \\\\{name} on the home network.");
            if public {
                println!("  \\\\{name}\\Public: the Public folder, read only, for anyone.");
            }
        }
        _ => println!("File sharing is off (an administrator switches it on: transom admin config set startup files yes)."),
    }
    if state == "on" {
        println!("Your folder is shared (with your sharing password). Stop: transom sharing off");
    } else {
        println!("Your folder isn't shared. Share it: transom sharing on");
    }
    Ok(())
}

/// `transom sharing on`: sets your sharing password, which shares your folder.
pub fn sharing_on() -> Result<(), String> {
    let tty = term::open_tty().map_err(|e| format!("no terminal: {e}"))?;
    println!("Your folder (without AppData, Settings and hidden files) will be shared on the home network while");
    println!("file sharing is on. Windows signs in to it with your name and a sharing password, which must not be");
    println!("your Transom password: Windows file sharing keeps it in a weaker form.");
    let current = term::prompt(&tty, "Your Transom password: ", false).map_err(|e| e.to_string())?.ok_or("cancelled")?;
    let a = term::prompt(&tty, "New sharing password: ", false).map_err(|e| e.to_string())?.ok_or("cancelled")?;
    let b = term::prompt(&tty, "New sharing password again: ", false).map_err(|e| e.to_string())?.ok_or("cancelled")?;
    if a != b {
        return Err("the two sharing passwords are different".into());
    }
    let (_, msg) = ask(&["sharing-on", &current, &a])?;
    println!("{msg}");
    Ok(())
}

/// `transom sharing off`: your folder is no longer shared.
pub fn sharing_off() -> Result<(), String> {
    let (_, msg) = ask(&["sharing-off"])?;
    println!("{msg}");
    Ok(())
}

/// Asks for a new password twice and checks the two match and the rule.
pub fn new_password(tty: &std::fs::File) -> Result<String, String> {
    let a = term::prompt(tty, "New password: ", false).map_err(|e| e.to_string())?.ok_or("cancelled")?;
    transom_config::password::check_new(&a)?;
    let b = term::prompt(tty, "New password again: ", false).map_err(|e| e.to_string())?.ok_or("cancelled")?;
    if a != b {
        return Err("the two passwords are different".into());
    }
    Ok(a)
}

/// Who am I, according to authd: (name, role, live session?).
pub fn whoami() -> Option<(String, String, bool)> {
    let conn = connect().ok()?;
    proto::send(&conn, &["whoami"]).ok()?;
    let mut r = BufReader::new(&conn);
    let a = proto::recv(&mut r).ok()??;
    (a.first()? == "ok").then(|| (a.get(1).cloned().unwrap_or_default(), a.get(2).cloned().unwrap_or_default(), a.get(3).is_some_and(|l| l == "live")))
}

/// `transom game-mode`: Game Mode until this command ends (Ctrl+C), for a
/// game Transom doesn't know is one (design 7; docs/system-ini.md).
pub fn game_mode() -> Result<(), String> {
    let conn = connect()?;
    proto::send(&conn, &["gamemode", "a game (transom game-mode)"]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    if ans[0] != "ok" {
        return Err(ans.get(1).cloned().unwrap_or_default());
    }
    println!("Game Mode is on until you press Ctrl+C (or close this window).");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    // Held until this process ends; the connection then closes.
    loop {
        std::thread::park();
    }
}

/// `transom game-mode status`: the games Game Mode is on for.
pub fn game_mode_status() -> Result<(), String> {
    let conn = connect()?;
    proto::send(&conn, &["gamemode-status"]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    match ans.get(1).filter(|s| !s.is_empty()) {
        Some(names) => println!("Game Mode is on for: {names}"),
        None => println!("Game Mode is off."),
    }
    Ok(())
}

