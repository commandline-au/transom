//! transom-login: sign-in on a console.
//!
//! transom-init runs one copy on every console (the `console` service). On
//! the desktop's console (`[roles.desktop]`, tty1) it starts the graphical
//! desktop: straight away for the live disc, otherwise after the graphical
//! sign-in screen (transom-compositor --greeter, run as the `greeter`
//! account). On other consoles it asks for a name and password in text.
//! transom-authd checks every password and logs every attempt.
//!
//! The session (a text shell or the desktop) runs as the user in a cgroup of
//! its own, while transom-login waits as root. When the session ends, every
//! process left in that cgroup is stopped, so nothing a user started lives
//! on after signing out. transom-init then starts a fresh sign-in.

use std::ffi::CString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;
use transom_config::accounts::{self, Accounts};
use transom_config::{drives, nvidia, proto, seat, term};

struct Signed {
    name: String,
    uid: u32,
    gid: u32,
    home: String,
    shell: String,
    role: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Desktop,
}

const COMPOSITOR: &str = "/usr/bin/transom-compositor";

fn main() {
    // transom-rdp, having checked the person's password with authd, starts
    // their remote desktop session: transom-login --remote NAME WxH.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--remote") {
        remote_session(args.get(2).map(String::as_str).unwrap_or(""), args.get(3).map(String::as_str).unwrap_or("1280x800"));
        return;
    }
    // A connection that brought no password: its sign-in screen, --remote-greeter WxH.
    if args.get(1).map(String::as_str) == Some("--remote-greeter") {
        remote_greeter(args.get(2).map(String::as_str).unwrap_or("1280x800"));
        return;
    }
    let tty = tty_name();
    // The terminal belongs to root between sessions.
    unsafe {
        libc::fchown(0, 0, 5);
        libc::fchmod(0, 0o620);
    }
    let blocked = nvidia::State::load().is_some_and(|st| st.state == "failed");
    let desktop = desktop_console().is_some_and(|c| c == tty) && Path::new(COMPOSITOR).exists() && has_display() && !blocked;
    if !desktop {
        banner();
    }
    if blocked && desktop_console().is_some_and(|c| c == tty) {
        println!("The desktop couldn't start with the NVIDIA driver, and the open driver (nouveau)");
        println!("can't take over until the computer restarts. Restart to use it (transom gpus says more).\n");
    }
    let tty_file = match term::open_tty() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("transom-login: no terminal: {e}");
            std::process::exit(1);
        }
    };
    loop {
        let (acc, problem) = match Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS))) {
            Ok(r) => r,
            Err(e) => {
                println!("Sign-in is unavailable: the built-in accounts are broken ({e}).");
                std::thread::sleep(Duration::from_secs(30));
                continue;
            }
        };
        if let Some(p) = problem {
            println!("Sign-in is unavailable: {}", p.error);
            println!("Fix that file (it is on the data disk), then restart.");
            std::thread::sleep(Duration::from_secs(30));
            continue;
        }
        if desktop {
            // A kiosk (R13, [kiosk]): its account signed in by itself, its
            // program as the whole desktop, until an administrator leaves it
            // (/run/transom/kiosk-off, until the next start).
            let k = transom_config::kiosk();
            if k.enabled && !acc.live && !Path::new("/run/transom/kiosk-off").exists() {
                match kiosk_check(&tty) {
                    Ok(s) => {
                        let mut extra = vec!["TRANSOM_KIOSK=1".to_string(), "TRANSOM_SHELL=transom-kiosk".to_string()];
                        if let Some(a) = &k.app {
                            extra.push(format!("TRANSOM_KIOSK_APP={a}"));
                        }
                        if let Some(u) = &k.url {
                            extra.push(format!("TRANSOM_KIOSK_URL={u}"));
                        }
                        KIOSK_ENV.with(|e| *e.borrow_mut() = extra);
                        run_session(&s, &tty, false, Kind::Desktop);
                        std::process::exit(0);
                    }
                    Err(e) => eprintln!("transom-login: kiosk: {e}"),
                }
            }
            let signed = if acc.live { check(accounts::LIVE, "", &tty, "desktop") } else { greeter(&acc, &tty) };
            match signed {
                Ok(s) => {
                    run_session(&s, &tty, acc.live, Kind::Desktop);
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("transom-login: {e}");
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
            }
        }
        let setup = transom_config::setup();
        if !acc.live && Path::new(accounts::FIRST_START).exists() {
            let ready = if setup.web { setup_screen(&tty_file, &tty, &setup) } else { first_start(&tty_file, &tty) };
            if !ready {
                continue;
            }
        }
        let (name, pw) = if acc.live {
            (accounts::LIVE.to_string(), String::new())
        } else {
            let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
            let ask = format!("{} sign-in: ", host.trim());
            let name = match &setup.page {
                Some(page) => prompt_with_page(&tty_file, &ask, &setup, page),
                None => term::prompt(&tty_file, &ask, true),
            };
            let Ok(Some(name)) = name else { std::process::exit(0) };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let Ok(Some(pw)) = term::prompt(&tty_file, "Password: ", false) else { std::process::exit(0) };
            (name, pw)
        };
        match check(&name, &pw, &tty, "text") {
            Ok(s) => {
                run_session(&s, &tty, acc.live, Kind::Text);
                std::process::exit(0);
            }
            Err(e) => {
                println!("{e}\n");
                if acc.live {
                    std::thread::sleep(Duration::from_secs(3));
                }
            }
        }
    }
}

/// The console the desktop runs on, if the desktop role is on.
fn desktop_console() -> Option<String> {
    let loaded = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).ok()?;
    let d = loaded.config.desktop;
    d.enabled.then_some(d.console)
}

/// Whether there is a graphics device to show the desktop on. Without one
/// (a server, or a VM with no screen) the console keeps text sign-in.
fn has_display() -> bool {
    fs::read_dir("/dev/dri").is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("card")))
}

fn tty_name() -> String {
    let p = unsafe { libc::ttyname(0) };
    if p.is_null() {
        return "?".into();
    }
    let s = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned();
    s.strip_prefix("/dev/").unwrap_or(&s).to_string()
}

fn banner() {
    let os = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let pretty = os.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or("Transom").trim_matches('"').to_string();
    let verified = fs::read_to_string("/sys/block/dm-0/dm/name").is_ok_and(|n| n.trim() == "transom-system");
    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let hash = cmdline.split_whitespace().find_map(|w| w.strip_prefix("transom.roothash=")).unwrap_or("");
    let data = fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .and_then(|t| t.lines().find(|l| l.split(' ').nth(4) == Some("/data")).and_then(|l| l.split(" - ").nth(1)).and_then(|r| r.split(' ').nth(1)).map(String::from));
    let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    println!();
    println!("  {pretty}");
    println!("  kernel      {}", kernel.trim());
    println!("  system      {}", if verified { "verified by dm-verity (read-only)" } else { "not verified" });
    println!("  root hash   {}...", &hash[..hash.len().min(16)]);
    println!("  data disk   {}", data.as_deref().unwrap_or("not present (settings, accounts and logs are kept in memory)"));
    println!("  host name   {}", host.trim());
    if std::path::Path::new(transom_config::HWTEST_ROOT_KEYS).exists() {
        println!("  HARDWARE TEST IMAGE: SSH is on and the developer's key signs in as root (docs/hardware-testing.md)");
    }
    println!();
    println!("Transom is ready");
    let _ = std::io::stdout().flush();
}

thread_local! {
    /// The kiosk's settings for its session (R13), when this is one.
    static KIOSK_ENV: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The kiosk's sign-in, asked of authd (which checks [kiosk] and logs it).
fn kiosk_check(tty: &str) -> Result<Signed, String> {
    let conn = UnixStream::connect(proto::SOCKET).map_err(|e| e.to_string())?;
    proto::send(&conn, &["kiosk-login", tty]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the sign-in service closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") if reply.len() >= 7 => Ok(Signed {
            name: reply[1].clone(),
            uid: reply[2].parse().map_err(|_| "bad reply")?,
            gid: reply[3].parse().map_err(|_| "bad reply")?,
            home: reply[4].clone(),
            shell: reply[5].clone(),
            role: reply[6].clone(),
        }),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "refused".into())),
    }
}

/// The Guest account's folder (R13): emptied before and after each of its
/// sessions, so nobody finds the last person's files.
fn empty_guest_home(s: &Signed) {
    if s.name != accounts::GUEST || s.uid != accounts::GUEST_UID {
        return;
    }
    let _ = fs::remove_dir_all(&s.home);
    own_dir(&s.home, s.uid, s.gid, 0o700);
}

/// The recovery key and a new password for an account (R15), to authd.
fn recover(name: &str, key: &str, new: &str, tty: &str) -> Result<String, String> {
    let conn = UnixStream::connect(proto::SOCKET).map_err(|_| "The sign-in service isn't running.".to_string())?;
    proto::send(&conn, &["recover", name, key, new, tty]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the sign-in service closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") => Ok(reply.get(1).cloned().unwrap_or_default()),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "The password wasn't changed.".into())),
    }
}

/// A system made to be copied, started for the first time: the person here
/// chooses its administrator's password. False: look again (it was chosen, or
/// wasn't accepted).
fn first_start(tty_file: &fs::File, tty: &str) -> bool {
    let ask = |msg: &[&str]| -> Result<String, String> {
        let conn = UnixStream::connect(proto::SOCKET).map_err(|_| "The sign-in service isn't running yet.".to_string())?;
        proto::send(&conn, msg).map_err(|e| e.to_string())?;
        let reply = proto::recv(&mut BufReader::new(&conn)).map_err(|e| e.to_string())?.ok_or("the sign-in service closed the connection")?;
        let text = reply.get(1).cloned().unwrap_or_default();
        if reply.first().is_some_and(|r| r == "ok") { Ok(text) } else { Err(text) }
    };
    let name = match ask(&["first-start"]) {
        Ok(n) if n.is_empty() => return true,
        Ok(n) => n,
        Err(e) => {
            println!("{e}");
            std::thread::sleep(Duration::from_secs(3));
            return false;
        }
    };
    println!("\nThis system is new. Choose the password of its administrator, '{name}'");
    println!("(8 characters or more). It is asked for at this console.\n");
    let Ok(Some(new)) = term::prompt(tty_file, "New password: ", false) else { std::process::exit(0) };
    if new.is_empty() {
        return false;
    }
    let Ok(Some(again)) = term::prompt(tty_file, "New password again: ", false) else { std::process::exit(0) };
    if new != again {
        println!("The two weren't the same.");
        return false;
    }
    match ask(&["first-start", &new, tty]) {
        Ok(_) => println!("\nThe password is set. Sign in as '{name}'.\n"),
        Err(e) => println!("{e}"),
    }
    false
}

/// An appliance waiting to be claimed (`[setup] by = web`): the product's
/// page and the setup code that page asks for, shown again when either
/// changes. Enter offers the console's own way instead (the network may be
/// what is wrong). True: claimed, go on to sign-in; false: look again.
fn setup_screen(tty_file: &fs::File, tty: &str, setup: &transom_config::Setup) -> bool {
    let ask = || -> Result<String, String> {
        let conn = UnixStream::connect(proto::SOCKET).map_err(|_| "The sign-in service isn't running yet.".to_string())?;
        proto::send(&conn, &["setup-code"]).map_err(|e| e.to_string())?;
        let reply = proto::recv(&mut BufReader::new(&conn)).map_err(|e| e.to_string())?.ok_or("the sign-in service closed the connection")?;
        let text = reply.get(1).cloned().unwrap_or_default();
        if reply.first().is_some_and(|r| r == "ok") { Ok(text) } else { Err(text) }
    };
    let product = setup.product.as_deref().map_or("its page".to_string(), |p| format!("{p}'s page"));
    let page = setup.page.clone().unwrap_or_default();
    let mut shown = String::new();
    loop {
        let code = match ask() {
            Ok(c) if c.is_empty() => return true,
            Ok(c) => c,
            Err(e) => {
                println!("{e}");
                std::thread::sleep(Duration::from_secs(3));
                return false;
            }
        };
        let text = format!(
            "\nThis appliance is new. To set it up, open {product}:\n\n{}\nand give it this setup code:   {code}\n\nPress Enter to choose the administrator's password at this console instead.\n",
            page_lines(&page)
        );
        if text != shown {
            print!("{text}");
            let _ = std::io::stdout().flush();
            shown = text;
        }
        let mut pfd = libc::pollfd { fd: tty_file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut pfd, 1, 3000) } > 0 {
            match term::prompt(tty_file, "", true) {
                Ok(Some(_)) => {}
                _ => std::process::exit(0),
            }
            first_start(tty_file, tty);
            return false;
        }
    }
}

/// An appliance's sign-in prompt, with where its page is above it, shown
/// again when the addresses change (the network may come after the prompt).
fn prompt_with_page(tty_file: &fs::File, ask: &str, setup: &transom_config::Setup, page: &str) -> std::io::Result<Option<String>> {
    let product = setup.product.as_deref().unwrap_or("This appliance's page");
    let mut shown = page_lines(page);
    print!("\n{product} is at:\n{shown}\n{ask}");
    let _ = std::io::stdout().flush();
    loop {
        let mut pfd = libc::pollfd { fd: tty_file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut pfd, 1, 3000) } != 0 {
            return term::prompt(tty_file, "", true);
        }
        let now = page_lines(page);
        if now != shown {
            print!("\n\n{product} is at:\n{now}\n{ask}");
            let _ = std::io::stdout().flush();
            shown = now;
        }
    }
}

/// The page to open, once for each of this computer's addresses (waiting
/// for one when there is none yet), as indented lines.
fn page_lines(page: &str) -> String {
    if !page.contains("{address}") {
        return format!("    {page}\n");
    }
    let addrs = addresses();
    if addrs.is_empty() {
        return "    (no network address yet: waiting for one)\n".into();
    }
    let mut out = String::new();
    for a in addrs {
        // VirtualBox's NAT: its address is the virtual machine's own, which
        // only the PC it runs on reaches, by its forwarded port.
        let vbox_nat = a.starts_with("10.0.2.") && fs::read_to_string("/sys/class/dmi/id/sys_vendor").is_ok_and(|v| v.trim() == "innotek GmbH");
        if vbox_nat {
            out += &format!("    {}   (on the PC it runs on)\n", page.replace("{address}", "localhost"));
        } else {
            out += &format!("    {}\n", page.replace("{address}", &a));
        }
    }
    out
}

/// This computer's IPv4 addresses, other than its own (127.x) and link-local
/// ones (169.254.x, which nobody else can reach).
fn addresses() -> Vec<String> {
    let mut out = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return out;
    }
    let mut p = list;
    while !p.is_null() {
        let ifa = unsafe { &*p };
        if !ifa.ifa_addr.is_null() && unsafe { (*ifa.ifa_addr).sa_family } as i32 == libc::AF_INET {
            let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
            let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
            if !ip.is_loopback() && !ip.is_link_local() && !out.contains(&ip.to_string()) {
                out.push(ip.to_string());
            }
        }
        p = ifa.ifa_next;
    }
    unsafe { libc::freeifaddrs(list) };
    out
}

/// Asks transom-authd whether this name and password may sign in./// Asks transom-authd whether this name and password may sign in.
/// `kind` is what the sign-in opens: "desktop" or "text" (a shell, which a
/// limited account is refused).
fn check(name: &str, pw: &str, tty: &str, kind: &str) -> Result<Signed, String> {
    let conn = loop {
        match UnixStream::connect(proto::SOCKET) {
            Ok(c) => break c,
            Err(_) => {
                println!("The sign-in service (transom-authd) isn't running yet; trying again...");
                std::thread::sleep(Duration::from_secs(3));
            }
        }
    };
    proto::send(&conn, &["login", name, pw, tty, kind]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the sign-in service closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") if reply.len() >= 7 => Ok(Signed {
            name: reply[1].clone(),
            uid: reply[2].parse().map_err(|_| "bad reply")?,
            gid: reply[3].parse().map_err(|_| "bad reply")?,
            home: reply[4].clone(),
            shell: reply[5].clone(),
            role: reply[6].clone(),
        }),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "Sign-in failed.".into())),
    }
}

thread_local! {
    /// The screen reader was in use when the person signed in (R14).
    static READER_CARRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Orca running as this account.
fn orca_running(uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(rd) = fs::read_dir("/proc") else { return false };
    rd.flatten().any(|e| {
        let p = e.path();
        fs::metadata(&p).is_ok_and(|m| m.uid() == uid) && fs::read(p.join("cmdline")).is_ok_and(|c| c.split(|b| *b == 0).take(2).any(|a| a.ends_with(b"/orca") || a == b"orca"))
    })
}

fn pipe() -> (OwnedFd, OwnedFd) {
    let mut fds = [0; 2];
    unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
}

/// The graphical sign-in screen: transom-compositor --greeter, run as the
/// `greeter` account. It sends `signin <name> <password>` on fd 3; the
/// answer (`ok` or `error <why>`) goes back on fd 4. Returns once someone
/// has signed in and the sign-in screen has closed.
fn greeter(acc: &Accounts, tty: &str) -> Result<Signed, String> {
    let g = acc.system.iter().find(|a| a.name == "greeter").cloned().ok_or("there is no 'greeter' account")?;
    let (from_greeter, greeter_out) = pipe();
    let (greeter_in, to_greeter) = pipe();
    let runtime = runtime_dir(g.uid, g.gid);
    own_dir(&g.home, g.uid, g.gid, 0o700);
    let cg = session_cgroup("greeter");
    let watch = DesktopWatch::before(&runtime);
    // The sound cards for the screen reader's voice while the sign-in
    // screen shows (R14); taken back when it closes.
    seat::set_all(g.uid, true);
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err("can't start the sign-in screen".into());
    }
    if pid == 0 {
        // The child: fds 3 and 4 are its pipes to here (dup2 clears close-on-exec).
        unsafe {
            libc::dup2(greeter_out.as_raw_fd(), 3);
            libc::dup2(greeter_in.as_raw_fd(), 4);
        }
        join_cgroup(cg.as_deref());
        become_user("greeter", g.uid, g.gid, "");
        redirect_output(&format!("{runtime}/desktop.log"));
        let mut env = session_env(&g.home, "greeter", "/usr/bin/false", &runtime);
        // Its own message bus (the compositor starts it), so the sign-in
        // screen can be on the accessibility bus for the screen reader (R14).
        env.push(format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"));
        if transom_config::system_access().sign_in_screen_reader {
            env.push("TRANSOM_SCREEN_READER=1".into());
        }
        exec(watch.program(), &[COMPOSITOR, "--greeter"], &env);
    }
    drop(greeter_out);
    drop(greeter_in);
    let watch = watch.start(pid);
    let mut reader = BufReader::new(fs::File::from(from_greeter));
    let mut writer = fs::File::from(to_greeter);
    let mut signed = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let f: Vec<String> = line.trim_end_matches('\n').split('\t').map(proto::decode).collect();
        // Forgot password (R15): authd checks the recovery key.
        if f.first().map(String::as_str) == Some("recover") && f.len() >= 4 {
            let answer = match recover(&f[1], &f[2], &f[3], tty) {
                Ok(m) => format!("ok: {m}"),
                Err(e) => format!("error: {e}"),
            };
            let _ = proto::send(&mut writer, &["recovered", &answer]);
            continue;
        }
        if f.first().map(String::as_str) != Some("signin") || f.len() < 3 {
            continue;
        }
        match check(&f[1], &f[2], tty, "desktop") {
            Ok(s) => {
                let _ = proto::send(&mut writer, &["ok"]);
                signed = Some(s);
                break;
            }
            Err(e) => {
                let _ = proto::send(&mut writer, &["error", &e]);
            }
        }
    }
    drop(writer);
    let mut status = 0;
    unsafe { libc::waitpid(pid, &mut status, 0) };
    // The screen reader in use at the sign-in screen goes on in the session
    // (a blind person who turned it on there needs it after), R14.
    if signed.is_some() && orca_running(g.uid) {
        READER_CARRY.with(|c| c.set(true));
    }
    end_cgroup(cg.as_deref());
    seat::set_all(g.uid, false);
    let _ = fs::remove_file(format!("{runtime}/bus"));
    if signed.is_none() {
        watch.after(status);
    }
    signed.ok_or_else(|| "the sign-in screen closed".to_string())
}

/// `/run/user/UID`, the user's runtime folder (Wayland and other sockets).
fn runtime_dir(uid: u32, gid: u32) -> String {
    let runtime = format!("/run/user/{uid}");
    let _ = fs::create_dir_all("/run/user");
    own_dir(&runtime, uid, gid, 0o700);
    runtime
}

/// Makes `path` a real folder owned by `uid`:`gid` with `mode` (its parents
/// made as needed, root's), never following a link: something else in its
/// place, such as a link the person planted in a folder of their own to aim
/// root's chown at /config, is removed first, and the folder is changed
/// through a descriptor opened without following links.
fn own_dir(path: &str, uid: u32, gid: u32, mode: u32) -> bool {
    use std::os::unix::fs::DirBuilderExt;
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_dir() => {}
        Ok(_) => {
            if fs::remove_file(path).is_err() {
                return false;
            }
        }
        Err(_) => {
            if let Some(parent) = Path::new(path).parent() {
                let _ = fs::create_dir_all(parent);
            }
        }
    }
    let _ = fs::DirBuilder::new().mode(0o700).create(path);
    let Ok(p) = CString::new(path) else { return false };
    let fd = unsafe { libc::open(p.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return false;
    }
    unsafe {
        libc::fchown(fd, uid, gid);
        libc::fchmod(fd, mode);
        libc::close(fd);
    }
    true
}

/// A cgroup for the session inside the console's, so `transom ps` shows it
/// as this user's session and it can be stopped as a whole
/// (transom_config::session). Its own processes go in `main`, so it can
/// hand the cpu, memory, io and pids controllers to the programs' cgroups
/// inside it; for that, transom-login itself moves out of the console's
/// cgroup into a `login` leaf (cgroup v2 lets only a cgroup without
/// processes of its own hand controllers on).
fn session_cgroup(name: &str) -> Option<String> {
    let own = transom_config::session::cgroup_of("self")?;
    let console = own.trim_end_matches('/').strip_suffix("/login").unwrap_or(own.trim_end_matches('/')).to_string();
    let root = transom_config::CGROUP_ROOT;
    if own.trim_end_matches('/') == console {
        let leaf = format!("{root}{console}/login");
        if fs::create_dir_all(&leaf).is_ok() {
            let _ = fs::write(format!("{leaf}/cgroup.procs"), "0");
        }
    }
    let _ = fs::write(format!("{root}{console}/cgroup.subtree_control"), CONTROLLERS);
    let dir = format!("{root}{console}/session-{name}");
    fs::create_dir_all(format!("{dir}/{}", transom_config::session::MAIN)).ok()?;
    let _ = fs::write(format!("{dir}/cgroup.subtree_control"), CONTROLLERS);
    Some(dir)
}

/// The controllers a session hands to its programs' cgroups.
const CONTROLLERS: &str = "+cpu +io +memory +pids";

/// Lets the person make cgroups inside their session's, as cgroup v2
/// delegation does: each program the desktop starts, and each bottle, gets
/// its own, so `transom ps` and Task Manager show which program a process
/// belongs to and a program can have limits of its own. The session's
/// limits, and stopping it as a whole, stay with the system.
fn delegate_cgroup(dir: Option<&str>, uid: u32, gid: u32) {
    let Some(d) = dir else { return };
    let main = format!("{d}/{}", transom_config::session::MAIN);
    for f in [format!("{d}"), format!("{d}/cgroup.procs"), format!("{d}/cgroup.threads"), format!("{d}/cgroup.subtree_control"), main.clone(), format!("{main}/cgroup.procs"), format!("{main}/cgroup.threads")] {
        let p = CString::new(f).unwrap();
        unsafe { libc::chown(p.as_ptr(), uid, gid) };
    }
}

/// Joins the session's cgroup (its `main` leaf).
fn join_cgroup(dir: Option<&str>) {
    if let Some(d) = dir {
        let _ = fs::write(format!("{d}/{}/cgroup.procs", transom_config::session::MAIN), "0");
    }
}

/// Stops everything left in a session's cgroup and removes it, with any
/// the person made inside it.
fn end_cgroup(dir: Option<&str>) {
    let Some(d) = dir else { return };
    let _ = fs::write(format!("{d}/cgroup.kill"), "1");
    for _ in 0..50 {
        if fs::read_to_string(format!("{d}/cgroup.procs")).is_ok_and(|p| p.trim().is_empty()) && children_empty(Path::new(d)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    remove_cgroup(Path::new(d));
}

fn children_empty(d: &Path) -> bool {
    fs::read_dir(d).map_or(true, |rd| {
        rd.flatten().filter(|e| e.path().is_dir()).all(|e| fs::read_to_string(e.path().join("cgroup.procs")).is_ok_and(|p| p.trim().is_empty()) && children_empty(&e.path()))
    })
}

fn remove_cgroup(d: &Path) {
    if let Ok(rd) = fs::read_dir(d) {
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            remove_cgroup(&e.path());
        }
    }
    let _ = fs::remove_dir(d);
}

fn fail(what: &str) -> ! {
    eprintln!("Couldn't start the session: {what}: {}", std::io::Error::last_os_error());
    std::thread::sleep(Duration::from_secs(3));
    unsafe { libc::_exit(1) }
}

fn become_user(name: &str, uid: u32, gid: u32, role: &str) {
    let n = CString::new(name).unwrap();
    unsafe {
        libc::fchown(0, uid, 5);
        if libc::initgroups(n.as_ptr(), gid) != 0 {
            fail("setting groups");
        }
        // A domain user (R13) gets the local groups every user account has
        // (the screens, the GPU, serial ports, Wi-Fi), and 'limited' when
        // their role is: the domain's groups don't hold these.
        if accounts::is_domain_uid(uid) {
            let mut extra: Vec<String> = Accounts::load(Path::new(accounts::DEFAULTS), None).map(|(a, _)| a.user_groups).unwrap_or_default();
            if role == "limited" {
                extra.push(accounts::LIMITED_GROUP.into());
            }
            let mut groups = vec![0 as libc::gid_t; 256];
            let n = libc::getgroups(groups.len() as i32, groups.as_mut_ptr());
            groups.truncate(n.max(0) as usize);
            for g in extra {
                let c = CString::new(g).unwrap();
                let gr = libc::getgrnam(c.as_ptr());
                if !gr.is_null() && !groups.contains(&(*gr).gr_gid) {
                    groups.push((*gr).gr_gid);
                }
            }
            if libc::setgroups(groups.len(), groups.as_ptr()) != 0 {
                fail("setting groups");
            }
        }
        if libc::setgid(gid) != 0 {
            fail("setting the group");
        }
        if libc::setuid(uid) != 0 {
            fail("setting the user");
        }
    }
}

fn redirect_output(path: &str) {
    // The previous desktop's log stays, as desktop.old.log: when a desktop
    // ends and the next starts, what ended it is there (found on the HP dv6,
    // where the compositor's last words were overwritten).
    if let Some(stem) = path.strip_suffix(".log") {
        let _ = std::fs::rename(path, format!("{stem}.old.log"));
    }
    let p = CString::new(path).unwrap();
    unsafe {
        // Appending, so every program writing to it carries on at its end
        // when the compositor empties it (transom-compositor's log_cap.rs).
        let fd = libc::open(p.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_APPEND | libc::O_CLOEXEC, 0o600);
        if fd >= 0 {
            libc::dup2(fd, 1);
            libc::dup2(fd, 2);
        }
    }
}

fn session_env(home: &str, name: &str, shell: &str, runtime: &str) -> Vec<String> {
    let term_var = std::env::var("TERM").unwrap_or_else(|_| "linux".into());
    let mut env = vec![
        format!("HOME={home}"),
        format!("USER={name}"),
        format!("LOGNAME={name}"),
        format!("SHELL={shell}"),
        "PATH=/usr/local/bin:/usr/bin".into(),
        // The region's locale (R15, [system] region).
        format!("LANG={}", transom_config::region::current().locale),
        format!("TERM={term_var}"),
        format!("XDG_RUNTIME_DIR={runtime}"),
    ];
    env.extend(access_env(&transom_config::access::load_from(Path::new(home))));
    env
}

/// The person's accessibility settings for the programs of their session
/// (R14; docs/accessibility.md): the pointer's size for programs that draw
/// their own (Windows programs through X11), GTK's and Qt's text size and
/// high contrast, and the accessibility bus for Qt programs while the
/// screen reader is used. Programs started before a change keep what they
/// had until they are started again.
fn access_env(a: &transom_config::access::Accessibility) -> Vec<String> {
    let mut env = vec![format!("XCURSOR_SIZE={}", a.pointer_pixels())];
    if a.high_contrast {
        // White on black, as Transom's own high contrast.
        env.push("GTK_THEME=HighContrastInverse".into());
    }
    if a.text_size != 100 {
        env.push(format!("GDK_DPI_SCALE={:.2}", a.text_size as f64 / 100.0));
        env.push(format!("QT_FONT_DPI={}", 96 * a.text_size / 100));
    }
    if a.screen_reader {
        env.push("QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1".into());
        env.push("ACCESSIBILITY_ENABLED=1".into());
    }
    env
}

fn exec(program: &str, argv: &[&str], env: &[String]) -> ! {
    let prog = CString::new(program).unwrap();
    let argv_c: Vec<CString> = argv.iter().map(|a| CString::new(*a).unwrap()).collect();
    let mut argv_p: Vec<*const libc::c_char> = argv_c.iter().map(|c| c.as_ptr()).collect();
    argv_p.push(std::ptr::null());
    let env_c: Vec<CString> = env.iter().map(|v| CString::new(v.as_str()).unwrap()).collect();
    let mut env_p: Vec<*const libc::c_char> = env_c.iter().map(|c| c.as_ptr()).collect();
    env_p.push(std::ptr::null());
    unsafe { libc::execve(prog.as_ptr(), argv_p.as_ptr(), env_p.as_ptr()) };
    fail(&format!("starting {program}"))
}

/// Runs the session as the user and waits for it to end; then stops
/// whatever it left behind.
fn run_session(s: &Signed, tty: &str, live: bool, kind: Kind) {
    empty_guest_home(s);
    // Home folder, made on first sign-in.
    if !Path::new(&s.home).exists() {
        own_dir(&s.home, s.uid, s.gid, 0o700);
    }
    let runtime = runtime_dir(s.uid, s.gid);
    let cg = session_cgroup(&s.name);
    delegate_cgroup(cg.as_deref(), s.uid, s.gid);
    // The desktop on the console may use the sound cards, webcams, game
    // controllers and other devices udev tagged for the person at the
    // computer, until it ends (transom_config::seat).
    if kind == Kind::Desktop {
        let _ = fs::write(seat::SEAT, format!("{}\n", s.uid));
        seat::set_all(s.uid, true);
    }
    let watch = DesktopWatch::before(&runtime);
    home_drive(s);
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        fail("starting a process");
    }
    if pid == 0 {
        if kind == Kind::Text {
            // The shell gets a process group of its own and the terminal.
            unsafe {
                libc::setpgid(0, 0);
                libc::signal(libc::SIGTTOU, libc::SIG_IGN);
                libc::tcsetpgrp(0, libc::getpid());
                libc::signal(libc::SIGTTOU, libc::SIG_DFL);
            }
        }
        join_cgroup(cg.as_deref());
        if kind == Kind::Desktop {
            realtime_limits();
        }
        if s.role == "limited" {
            limited_view(s.uid);
        }
        become_user(&s.name, s.uid, s.gid, &s.role);
        let _ = std::env::set_current_dir(&s.home);
        let mut env = session_env(&s.home, &s.name, &s.shell, &runtime);
        env.extend(KIOSK_ENV.with(|e| e.borrow().clone()));
        match kind {
            Kind::Desktop => {
                env.push("XDG_SESSION_TYPE=wayland".into());
                env.push("XDG_CURRENT_DESKTOP=Transom".into());
                env.push(format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"));
                if READER_CARRY.with(|c| c.get()) {
                    env.push("TRANSOM_SCREEN_READER=1".into());
                }
                redirect_output(&format!("{runtime}/desktop.log"));
                exec(watch.program(), &[COMPOSITOR], &env);
            }
            Kind::Text => {
                if live {
                    println!("Live session: signed in as 'live', an administrator with no password.");
                    println!("Without a data disk, nothing is kept after switching off.");
                    println!("To make your own account: transom admin account add NAME --admin");
                } else {
                    println!("Signed in as {} ({}) on {tty}.", s.name, s.role);
                }
                println!("'transom help' lists the system commands; 'exit' signs out.\n");
                let base = Path::new(&s.shell).file_name().and_then(|n| n.to_str()).unwrap_or("sh");
                let argv0 = format!("-{base}");
                exec(&s.shell, &[&argv0], &env);
            }
        }
    }
    if kind == Kind::Text {
        unsafe { libc::setpgid(pid, pid) };
    }
    let watch = if kind == Kind::Desktop { Some(watch.start(pid)) } else { None };
    let mut status = 0;
    unsafe { libc::waitpid(pid, &mut status, 0) };
    let _ = fs::remove_file(format!("{}/{pid}", drives::LIMITED_SESSIONS));
    let _ = volumes_request(&format!("net-forget {}", s.uid));
    end_cgroup(cg.as_deref());
    empty_guest_home(s);
    if let Some(w) = watch {
        w.after(status);
    }
    if kind == Kind::Desktop {
        seat::set_all(s.uid, false);
        let _ = fs::remove_file(seat::SEAT);
        // the session's bus went with the session; its socket mustn't stay
        // behind for the next session to take for a running bus
        let _ = fs::remove_file(format!("{runtime}/bus"));
    }
}

/// A remote desktop session (docs/remote.md): the person's desktop drawn in
/// memory by transom-compositor --remote, in a runtime folder of its own
/// (/run/user/UID/remote), so it doesn't meet a session at the computer.
/// Only root (transom-rdp) may ask; it has checked the password already.
fn remote_session(name: &str, size: &str) {
    if unsafe { libc::getuid() } != 0 {
        eprintln!("transom-login --remote is for transom-rdp");
        std::process::exit(1);
    }
    if !size.split_once('x').is_some_and(|(w, h)| w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok()) {
        eprintln!("transom-login: '{size}' isn't a size like 1280x800");
        std::process::exit(1);
    }
    let Ok((acc, _)) = Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS))) else {
        eprintln!("transom-login: the accounts can't be read");
        std::process::exit(1);
    };
    let s = match acc.users.iter().find(|u| u.name == name) {
        Some(u) => Signed { name: u.name.clone(), uid: u.uid, gid: u.gid, home: u.home.clone(), shell: u.shell.clone(), role: u.role.word().to_string() },
        // A domain user (R13), whom authd has signed in already.
        None => match accounts::domain_user_named(name) {
            Some(d) => Signed { name: d.name, uid: d.uid, gid: d.gid, home: d.home, shell: d.shell, role: d.role.word().to_string() },
            None => {
                eprintln!("transom-login: there is no account '{name}'");
                std::process::exit(1);
            }
        },
    };
    if !Path::new(&s.home).exists() {
        own_dir(&s.home, s.uid, s.gid, 0o700);
    }
    let base = runtime_dir(s.uid, s.gid);
    let runtime = format!("{base}/remote");
    own_dir(&runtime, s.uid, s.gid, 0o700);
    let cg = session_cgroup(&format!("{}-remote", s.name));
    delegate_cgroup(cg.as_deref(), s.uid, s.gid);
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        fail("starting a process");
    }
    if pid == 0 {
        unsafe { libc::setsid() };
        join_cgroup(cg.as_deref());
        if s.role == "limited" {
            limited_view(s.uid);
        }
        become_user(&s.name, s.uid, s.gid, &s.role);
        let _ = std::env::set_current_dir(&s.home);
        let mut env = session_env(&s.home, &s.name, &s.shell, &runtime);
        env.push("XDG_SESSION_TYPE=wayland".into());
        env.push("XDG_CURRENT_DESKTOP=Transom".into());
        env.push(format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"));
        redirect_output(&format!("{runtime}/desktop.log"));
        exec(COMPOSITOR, &[COMPOSITOR, "--remote", size], &env);
    }
    let mut status = 0;
    unsafe { libc::waitpid(pid, &mut status, 0) };
    let _ = fs::remove_file(format!("{}/{pid}", drives::LIMITED_SESSIONS));
    end_cgroup(cg.as_deref());
}

/// The sign-in screen of a remote desktop connection that brought no name
/// and password (Windows' Remote Desktop Connection sends them only when
/// they are saved): transom-compositor --remote --greeter, as the `greeter`
/// account, in a runtime folder of its own (/run/user/UID/remote). Once
/// someone has signed in, prints `signed NAME UID` for transom-rdp, which
/// starts their session. TRANSOM_SIGNIN_NAME is the name the connection
/// gave, if any; TRANSOM_SIGNIN_ONLY whose session is running (one person
/// at a time).
fn remote_greeter(size: &str) {
    if unsafe { libc::getuid() } != 0 {
        eprintln!("transom-login --remote-greeter is for transom-rdp");
        std::process::exit(1);
    }
    let only = std::env::var("TRANSOM_SIGNIN_ONLY").ok().filter(|n| !n.is_empty());
    let hint = std::env::var("TRANSOM_SIGNIN_NAME").unwrap_or_default();
    let Ok((acc, _)) = Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS))) else {
        eprintln!("transom-login: the accounts can't be read");
        std::process::exit(1);
    };
    let Some(g) = acc.system.iter().find(|a| a.name == "greeter").cloned() else {
        eprintln!("transom-login: there is no 'greeter' account");
        std::process::exit(1);
    };
    let (from_greeter, greeter_out) = pipe();
    let (greeter_in, to_greeter) = pipe();
    let base = runtime_dir(g.uid, g.gid);
    let runtime = format!("{base}/remote");
    own_dir(&runtime, g.uid, g.gid, 0o700);
    own_dir(&g.home, g.uid, g.gid, 0o700);
    let cg = session_cgroup("greeter-remote");
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        fail("starting a process");
    }
    if pid == 0 {
        unsafe {
            libc::setsid();
            libc::dup2(greeter_out.as_raw_fd(), 3);
            libc::dup2(greeter_in.as_raw_fd(), 4);
        }
        join_cgroup(cg.as_deref());
        become_user("greeter", g.uid, g.gid, "");
        redirect_output(&format!("{runtime}/desktop.log"));
        let mut env = session_env(&g.home, "greeter", "/usr/bin/false", &runtime);
        env.push(format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"));
        env.push(format!("TRANSOM_SIGNIN_NAME={hint}"));
        env.push(format!("TRANSOM_SIGNIN_WHY={}", std::env::var("TRANSOM_SIGNIN_WHY").unwrap_or_default()));
        exec(COMPOSITOR, &[COMPOSITOR, "--remote", size, "--greeter"], &env);
    }
    drop(greeter_out);
    drop(greeter_in);
    let mut reader = BufReader::new(fs::File::from(from_greeter));
    let mut writer = fs::File::from(to_greeter);
    let mut signed = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // (No password reset here: the recovery key is for at the computer.)
        let f: Vec<String> = line.trim_end_matches('\n').split('\t').map(proto::decode).collect();
        if f.first().map(String::as_str) != Some("signin") || f.len() < 3 {
            continue;
        }
        // The password first: only someone who may sign in learns that the
        // remote desktop is in use, and by whom.
        let answer = check(&f[1], &f[2], "remote", "desktop").and_then(|s| match &only {
            Some(o) if *o != s.name => Err(format!("{o} is using the remote desktop. Try again once they have signed out.")),
            _ => Ok(s),
        });
        match answer {
            Ok(s) => {
                let _ = proto::send(&mut writer, &["ok"]);
                signed = Some(s);
                break;
            }
            Err(e) => {
                let _ = proto::send(&mut writer, &["error", &e]);
            }
        }
    }
    drop(writer);
    let mut status = 0;
    unsafe { libc::waitpid(pid, &mut status, 0) };
    end_cgroup(cg.as_deref());
    let _ = fs::remove_file(format!("{runtime}/bus"));
    if let Some(s) = signed {
        println!("signed {} {}", s.name, s.uid);
    }
}

/// A limited account's own view of the system (R13, docs/accounts.md,
/// Limited accounts), made in the session's process before it becomes the
/// person: a mount namespace of its own, which follows the system's
/// mounts except under /volumes, where transom-volumes puts only the drives
/// limited accounts may use (internal disks, allowed USB drives); the
/// removable drives they may not use are taken out here, before anything of
/// theirs runs. Registered in drives::LIMITED_SESSIONS (by this process's
/// number, once it is in its namespace) for transom-volumes to keep up to
/// date. Anything failing stops the session: never a limited session with
/// the full view.
fn limited_view(uid: u32) {
    let none = std::ptr::null::<libc::c_char>();
    let m = |target: &str, flags: libc::c_ulong| {
        let t = CString::new(target).unwrap();
        unsafe { libc::mount(none, t.as_ptr(), none, flags, std::ptr::null()) == 0 }
    };
    if unsafe { libc::unshare(libc::CLONE_NEWNS) } != 0 {
        fail("making the limited session's own view of the drives");
    }
    // Receives the system's mounts (the data disk, a program's FUSE folder);
    // its own changes stay its own. /volumes: a peer group of its own,
    // shared with the session's sandboxes (bottles, Flatpak), not the system's.
    if !m("/", libc::MS_REC | libc::MS_SLAVE) || !m(drives::VOLUMES, libc::MS_REC | libc::MS_PRIVATE) || !m(drives::VOLUMES, libc::MS_REC | libc::MS_SHARED) {
        fail("making the limited session's own view of the drives");
    }
    for l in drives::blocked().into_iter().chain(drives::others_network(uid)) {
        let t = CString::new(format!("{}/{l}", drives::VOLUMES)).unwrap();
        unsafe { libc::umount2(t.as_ptr(), libc::MNT_DETACH) };
    }
    // Installed programs only: nothing runs from the places the person can
    // write to (their folder, temporary folders, shared memory, their
    // runtime folder) or from any drive; the kernel refuses a program or
    // library there whatever starts it, and Transom's Wine refuses a
    // Windows program there (recipes/wine, noexec-images.patch).
    if transom_config::limited().installed_only {
        let home = Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS))).ok().and_then(|(a, _)| a.by_uid(uid).map(|x| x.home.clone()));
        let mut places: Vec<String> = vec!["/tmp".into(), "/dev/shm".into(), "/var/tmp".into(), format!("/run/user/{uid}")];
        places.extend(home);
        places.extend(mounts_under(drives::VOLUMES));
        for p in places {
            if Path::new(&p).is_dir() && !noexec(&p) {
                fail(&format!("making {p} a place where programs don't run"));
            }
        }
    }
    let _ = fs::create_dir_all(drives::LIMITED_SESSIONS);
    let me = unsafe { libc::getpid() };
    if fs::write(format!("{}/{me}", drives::LIMITED_SESSIONS), format!("{uid}\n")).is_err() {
        fail("registering the limited session");
    }
}

/// One request to transom-volumes (root only); its answer.
fn volumes_request(req: &str) -> Result<String, String> {
    let mut s = UnixStream::connect("/run/transom/volumes.sock").map_err(|e| e.to_string())?;
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).map_err(|e| e.to_string())?;
    match line.trim_end().split_once('\t') {
        Some(("ok", t)) => Ok(t.to_string()),
        Some((_, e)) => Err(e.to_string()),
        None => Err("no answer".into()),
    }
}

/// A domain user's AD home folder as their home drive (R13, `[domain]
/// home_drive`, H: by default), with the Kerberos ticket their sign-in
/// made; skipped (logged) when it can't be reached, as offline.
fn home_drive(s: &Signed) {
    let Ok(unc) = fs::read_to_string(format!("/run/transom/domain-homes/{}", s.uid)) else { return };
    let _ = fs::remove_file(format!("/run/transom/domain-homes/{}", s.uid));
    let Some(letter) = transom_config::domain().home_drive else { return };
    match volumes_request(&format!("net-mount {} {} {letter} {}\n\n\n", s.uid, s.gid, unc.trim())) {
        Ok(l) => eprintln!("transom-login: {}'s home drive {l}: is {}", s.name, unc.trim()),
        Err(e) => eprintln!("transom-login: {}'s home drive {}: {e}", s.name, unc.trim()),
    }
}

/// The mount points below `dir` in this process's view.
fn mounts_under(dir: &str) -> Vec<String> {
    fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split(' ').nth(4).map(String::from))
        .filter(|t| t.starts_with(&format!("{dir}/")))
        .collect()
}

/// Makes `path` (a mount point, or any folder: it is bound onto itself
/// first) noexec in this view, keeping its other flags.
fn noexec(path: &str) -> bool {
    let t = CString::new(path).unwrap();
    let none = std::ptr::null::<libc::c_char>();
    let is_mount = mounts_under("").iter().any(|m| m == path) || fs::read_to_string("/proc/self/mountinfo").unwrap_or_default().lines().any(|l| l.split(' ').nth(4) == Some(path));
    if !is_mount && unsafe { libc::mount(t.as_ptr(), t.as_ptr(), none, libc::MS_BIND, std::ptr::null()) } != 0 {
        return false;
    }
    let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(t.as_ptr(), &mut vfs) } != 0 {
        return false;
    }
    let mut flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_NOEXEC | libc::MS_NOSUID | libc::MS_NODEV;
    if vfs.f_flag & libc::ST_RDONLY != 0 {
        flags |= libc::MS_RDONLY;
    }
    unsafe { libc::mount(none, t.as_ptr(), none, flags, std::ptr::null()) == 0 }
}

/// Lets the desktop session's sound server run its audio threads at
/// real-time priority, so sound doesn't break up when the computer is busy
/// (PipeWire asks for priority 88; Arch gives its 'pipewire' group the same
/// limits). Each real-time thread may use at most two seconds of processor
/// time without sleeping, so a runaway one is stopped; the kernel keeps 5% of
/// each processor for everything else meanwhile, so the PC doesn't freeze.
/// (It was 200 ms, rtkit's figure, until 2026-12-19: PipeWire catching up
/// after the computer had stalled for a moment went past it, and the kernel
/// killed it, and everyone's sound with it.)
fn realtime_limits() {
    let set = |res, v: u64| unsafe {
        let l = libc::rlimit { rlim_cur: v, rlim_max: v };
        libc::setrlimit(res, &l);
    };
    set(libc::RLIMIT_RTPRIO, 95);
    set(libc::RLIMIT_RTTIME, 2_000_000);
    // Nice level down to -19 (the limit is 20 minus the level).
    set(libc::RLIMIT_NICE, 39);
}

/// The desktop on the NVIDIA driver (transom-config's nvidia.rs): if the
/// compositor ends with an error, or hasn't started drawing, within
/// `DESKTOP_START` of starting, the driver is given up for nouveau (unloaded,
/// nouveau loaded, the failure kept on the data disk, the person told) and
/// the sign-in screen starts again on it. Never a black screen: if nouveau
/// can't take over now, the console falls back to text sign-in, saying to
/// restart. Does nothing unless the NVIDIA driver is in use.
struct DesktopWatch {
    /// The compositor's renderer file: written once it draws.
    renderer: String,
    nvidia: Option<nvidia::State>,
}

const DESKTOP_START: Duration = Duration::from_secs(30);

struct Watching {
    w: DesktopWatch,
    started: std::time::Instant,
    timed_out: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl DesktopWatch {
    fn before(runtime: &str) -> DesktopWatch {
        let renderer = format!("{runtime}/transom-renderer");
        let nvidia = nvidia::State::load().filter(|st| st.state == "loaded");
        if nvidia.is_some() {
            let _ = fs::remove_file(&renderer);
        }
        DesktopWatch { renderer, nvidia }
    }

    /// What to start: the compositor, or for the test hook's first try
    /// (transom.nvidia.test=desktop-fails) a program that fails at once.
    fn program(&self) -> &'static str {
        if self.nvidia.as_ref().is_some_and(|st| st.test == "desktop-fails") { "/usr/bin/false" } else { COMPOSITOR }
    }

    fn start(self, pid: i32) -> Watching {
        let timed_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if self.nvidia.is_some() {
            let (renderer, flag) = (self.renderer.clone(), timed_out.clone());
            std::thread::spawn(move || {
                let until = std::time::Instant::now() + DESKTOP_START;
                while std::time::Instant::now() < until {
                    if Path::new(&renderer).exists() || !alive(pid) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                unsafe { libc::kill(pid, libc::SIGKILL) };
            });
        }
        Watching { w: self, started: std::time::Instant::now(), timed_out }
    }
}

/// Whether a child is still running (not ended, nor ended and unreaped).
fn alive(pid: i32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.rsplit_once(')').is_some_and(|(_, rest)| !rest.trim_start().starts_with('Z')))
}

impl Watching {
    /// After the compositor ended (`status` from waitpid).
    fn after(self, status: i32) {
        let Some(mut st) = self.w.nvidia else { return };
        let drew = fs::read_to_string(&self.w.renderer).ok();
        let why = if self.timed_out.load(std::sync::atomic::Ordering::SeqCst) {
            format!("the desktop hadn't started drawing after {} seconds", DESKTOP_START.as_secs())
        } else if drew.is_none() && self.started.elapsed() < DESKTOP_START && status != 0 {
            let code = if libc::WIFEXITED(status) { format!("exit code {}", libc::WEXITSTATUS(status)) } else { format!("signal {}", libc::WTERMSIG(status)) };
            format!("the desktop couldn't start on it ({code}; desktop.log in the sign-in screen's or your runtime folder says more)")
        } else if drew.as_deref().is_some_and(|r| {
            let first = r.lines().next().unwrap_or("");
            (first.contains("llvmpipe") || first.contains("softpipe")) && nvidia_drives_screen()
        }) {
            "the desktop could only draw in software on it".to_string()
        } else {
            return;
        };
        eprintln!("transom-login: the NVIDIA driver failed: {why}");
        if !nvidia::fail(&mut st, &why) {
            // nouveau can't take over until a restart: text sign-in here.
            std::process::exit(0);
        }
    }
}

/// Whether an NVIDIA card drives the screen (not a hybrid laptop's
/// discrete one, where the desktop draws on the other GPU anyway).
fn nvidia_drives_screen() -> bool {
    nvidia::cards_in(Path::new("/sys")).iter().any(|c| c.boot_vga)
}
