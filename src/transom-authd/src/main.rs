//! transom-authd: the only way to change the system (design 3.3).
//!
//! Clients connect to /run/transom/authd.sock. authd knows who they are from
//! the socket (SO_PEERCRED), asks for the right password through the client's
//! prompt, and only then carries out the change itself. It also checks every
//! sign-in for transom-login. Every request and sign-in is written to its
//! log (/data/logs/authd.log): who asked, from which session, what for, who
//! approved, and the result.

mod actions;
mod bottles;
mod domain;
mod vpn;
mod flatpak;
mod fuse;
mod gamemode;
mod install;
mod keyring;
mod printers;
mod recovery;
mod roles;
mod secure;
mod secureboot;
mod setup;
mod sharing;

use actions::Action;
use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use transom_config::accounts::{self, Accounts, Role};
use transom_config::{password, proto};

static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
/// Serialises changes to the account and settings files.
pub static FILES: Mutex<()> = Mutex::new(());
/// Recent wrong passwords, per account name (and per caller for requests).
static FAILURES: OnceLock<Mutex<HashMap<String, Vec<Instant>>>> = OnceLock::new();

/// Password checks in progress, per key (see Attempt).
static BUSY: OnceLock<(Mutex<HashSet<String>>, Condvar)> = OnceLock::new();
/// Connections open at once, per uid (root's aren't counted).
static OPEN: OnceLock<Mutex<HashMap<u32, usize>>> = OnceLock::new();
/// More than this many connections at once from one account are refused:
/// a desktop holds one (the secure prompt) and a few more while asking, so
/// this only stops a program opening thousands to use up authd's threads.
const MAX_OPEN: usize = 16;

const MAX_FAILURES: usize = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(60);

pub fn log(msg: &str) {
    let out = std::io::stdout();
    let mut lock = out.lock();
    let _ = writeln!(lock, "{}", clean(msg));
    let _ = lock.flush();
}

fn main() {
    let _ = std::fs::remove_file(proto::SOCKET);
    let listener = match UnixListener::bind(proto::SOCKET) {
        Ok(l) => l,
        Err(e) => {
            log(&format!("cannot listen on {}: {e}", proto::SOCKET));
            std::process::exit(1);
        }
    };
    let _ = std::fs::set_permissions(proto::SOCKET, std::os::unix::fs::PermissionsExt::from_mode(0o666));
    match load_accounts() {
        Ok(acc) if acc.live => log("ready (live session: no user accounts, the live account approves with a confirmation)"),
        Ok(acc) => log(&format!("ready ({}, {})", plural(acc.users.len(), "user account"), plural(acc.admins().count(), "administrator"))),
        Err(e) => log(&format!("ready, but sign-in is blocked: {e}")),
    }
    for conn in listener.incoming().flatten() {
        let Ok((uid, _)) = proto::peer(&conn) else { continue };
        if uid != 0 {
            let mut open = OPEN.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
            let n = open.entry(uid).or_default();
            if *n >= MAX_OPEN {
                drop(open);
                let _ = proto::send(&conn, &["error", "too many requests at once"]);
                continue;
            }
            *n += 1;
        }
        std::thread::spawn(move || {
            if let Err(e) = handle(conn) {
                log(&format!("connection ended: {}", clean(&e)));
            }
            if uid != 0 {
                if let Some(n) = OPEN.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().get_mut(&uid) {
                    *n = n.saturating_sub(1);
                }
            }
        });
    }
}

/// One password check at a time for a key (an account, or a caller's
/// requests), from just before the limit is checked until a wrong answer
/// has been recorded: parallel connections otherwise all passed the limit
/// before any of their failures counted, so far more than five guesses a
/// minute got through.
pub struct Attempt(String);

impl Attempt {
    pub fn begin(key: &str) -> Attempt {
        let (m, c) = BUSY.get_or_init(|| (Mutex::new(HashSet::new()), Condvar::new()));
        let mut busy = m.lock().unwrap();
        while busy.contains(key) {
            busy = c.wait(busy).unwrap();
        }
        busy.insert(key.to_string());
        Attempt(key.to_string())
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        let (m, c) = BUSY.get_or_init(|| (Mutex::new(HashSet::new()), Condvar::new()));
        m.lock().unwrap().remove(&self.0);
        c.notify_all();
    }
}

/// Text for the log with control characters shown as \n, \t ...: a value
/// in a request can't add a line that looks like authd's own ("approved by").
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// The accounts as they are now (read fresh for every request).
pub fn load_accounts() -> Result<Accounts, String> {
    let (acc, problem) = Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS))).map_err(|e| e.to_string())?;
    if let Some(p) = problem {
        return Err(format!("{} (fix the file; until then nobody can sign in)", p.error));
    }
    Ok(acc)
}

pub fn stored_hash(name: &str) -> Option<String> {
    accounts::load_passwords(Path::new(accounts::PASSWORDS)).ok()?.into_iter().find(|(n, _)| n == name).map(|(_, p)| p.hash)
}

/// Where a process runs: its unit (e.g. console@ttyS0) and whether that is at
/// the computer itself.
pub struct Session {
    pub unit: String,
    pub local: bool,
}

fn session_of(pid: i32) -> Session {
    let cg = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    let path = cg.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or("").to_string();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let unit = parts.get(1).copied().unwrap_or("?").to_string();
    // Consoles are at the computer itself; the admin shell inherits its
    // caller's place, so treat it as local only when it was opened locally.
    let local = unit.starts_with("console@");
    Session { unit, local }
}

pub fn too_many(key: &str) -> bool {
    let map = FAILURES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut m = map.lock().unwrap();
    let v = m.entry(key.to_string()).or_default();
    v.retain(|t| t.elapsed() < FAILURE_WINDOW);
    v.len() >= MAX_FAILURES
}

pub fn failed(key: &str) {
    let map = FAILURES.get_or_init(|| Mutex::new(HashMap::new()));
    map.lock().unwrap().entry(key.to_string()).or_default().push(Instant::now());
    // Slow down guessing.
    std::thread::sleep(Duration::from_secs(2));
}

fn handle(conn: UnixStream) -> Result<(), String> {
    let (uid, pid) = proto::peer(&conn).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(conn.try_clone().map_err(|e| e.to_string())?);
    // The first message comes at once; answers to a prompt may take a person
    // a while, and the secure prompt's and game mode's connections stay open.
    let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
    let Some(msg) = proto::recv(&mut reader).map_err(|e| e.to_string())? else { return Ok(()) };
    let _ = conn.set_read_timeout(None);
    let session = session_of(pid);
    match msg[0].as_str() {
        "whoami" => {
            let acc = load_accounts().ok();
            let me = acc.as_ref().and_then(|a| a.by_uid(uid));
            let dom = if me.is_none() { accounts::domain_user(uid) } else { None };
            let (name, role) = match (me, &dom) {
                (Some(a), _) => (a.name.clone(), a.role.word()),
                (None, Some(d)) => (d.name.clone(), d.role.word()),
                _ => (uid.to_string(), "unknown"),
            };
            proto::send(&conn, &["ok", &name, role, if acc.is_some_and(|a| a.live) { "live" } else { "" }]).map_err(|e| e.to_string())
        }
        // The fifth field is what the sign-in opens: "desktop" or "text"
        // (a shell); without it, a shell. Remote desktop is "remote".
        "login" if msg.len() == 4 || msg.len() == 5 => {
            let kind = if msg[3] == "remote" { "desktop" } else { msg.get(4).map_or("text", String::as_str) };
            login(&conn, uid, &msg[1], &msg[2], &msg[3], kind)
        }
        // The kiosk's automatic sign-in (R13): transom-login only, for the
        // account [kiosk] names (a local one, never an administrator).
        "kiosk-login" if msg.len() == 2 => kiosk_login(&conn, uid, &msg[1]),
        // The sign-in screen's Forgot password (R15): transom-login only.
        "recover" if msg.len() == 5 => {
            let r = recovery::recover(uid, &msg[1], &msg[2], &msg[3], &msg[4]);
            match r {
                Ok(m) => proto::send(&conn, &["ok", &m]),
                Err(e) => proto::send(&conn, &["error", &e]),
            }
            .map_err(|e| e.to_string())
        }
        // A copied system's first start: transom-login only.
        "first-start" if msg.len() == 1 || msg.len() == 3 => {
            match recovery::first_start(uid, (msg.len() == 3).then(|| (msg[1].as_str(), msg[2].as_str()))) {
                Ok(m) => proto::send(&conn, &["ok", &m]),
                Err(e) => proto::send(&conn, &["error", &e]),
            }
            .map_err(|e| e.to_string())
        }
        // An appliance's first start (setup.rs): the code its console shows,
        // and the management service's requests.
        "setup-code" => match setup::console(uid) {
            Ok(m) => proto::send(&conn, &["ok", &m]),
            Err(e) => proto::send(&conn, &["error", &e]),
        }
        .map_err(|e| e.to_string()),
        "manage" => setup::manage(&conn, uid, &msg),
        // The update-check service's unattended install (R15).
        "update-auto" => match install::auto_update(uid) {
            Ok(m) => proto::send(&conn, &["ok", &m]),
            Err(e) => proto::send(&conn, &["error", &e]),
        }
        .map_err(|e| e.to_string()),
        // Whether a recovery key is set (Settings shows when it was made).
        "recovery-status" => {
            let made = recovery::made().map(|d| d.to_string()).unwrap_or_default();
            proto::send(&conn, &["ok", &made]).map_err(|e| e.to_string())
        }
        "password" if msg.len() == 3 => own_password(&conn, uid, &session, &msg[1], &msg[2]),
        "check" if msg.len() == 2 => check_own(&conn, uid, &session, &msg[1]),
        // A script's run under application control (R13): logged for IT,
        // with who ran it (transom scripts check).
        "script-run" if msg.len() == 3 => {
            let who = load_accounts().ok().and_then(|a| a.by_uid(uid).map(|x| x.name.clone())).or_else(|| accounts::domain_user(uid).map(|d| d.name)).unwrap_or(format!("uid {uid}"));
            let line = |s: &str| s.chars().filter(|c| !c.is_control()).take(400).collect::<String>();
            log(&format!("script by {who}: {}: {}", line(&msg[1]), line(&msg[2])));
            Ok(())
        }
        // A limited account was refused something (R13): logged for IT. Only
        // a limited account's own processes may say so.
        "limited-refused" if msg.len() == 2 => {
            if let Some(a) = load_accounts().ok().as_ref().and_then(|a| a.by_uid(uid)).filter(|a| a.role == Role::Limited) {
                log(&format!("limited account {}: refused: {}", a.name, msg[1]));
            }
            Ok(())
        }
        "sharing-on" | "sharing-off" | "sharing-status" => sharing::handle(&conn, uid, &session, &msg),
        "fuse-mount" if msg.len() == 3 => fuse::mount(&conn, uid, &msg[1], &msg[2]),
        // A person's own network drive (R13): no password asked, it opens
        // only what their own sign-in or credentials open.
        "net-mount" if msg.len() == 6 => {
            let gid = load_accounts().ok().and_then(|a| a.by_uid(uid).map(|u| u.gid)).or_else(|| accounts::domain_user(uid).map(|d| d.gid)).unwrap_or(uid);
            let r = actions::net_request(&format!("net-mount {uid} {gid} {} {}\n{}\n{}\n{}", msg[1], msg[2], msg[3], msg[4], msg[5]));
            log(&format!("network drive {} for uid {uid}: {}", msg[2], match &r { Ok(l) => format!("{l}:"), Err(e) => e.clone() }));
            match r {
                Ok(l) => proto::send(&conn, &["ok", &l]).map_err(|e| e.to_string()),
                Err(e) => proto::send(&conn, &["error", &e]).map_err(|e| e.to_string()),
            }
        }
        "net-unmount" if msg.len() == 2 => match actions::net_request(&format!("net-unmount {uid} {}", msg[1])) {
            Ok(t) => proto::send(&conn, &["ok", &t]).map_err(|e| e.to_string()),
            Err(e) => proto::send(&conn, &["error", &e]).map_err(|e| e.to_string()),
        },
        "fuse-unmount" if msg.len() == 2 => fuse::unmount(&conn, uid, &msg[1]),
        // VPN connections (R14): any signed-in account may use one an
        // administrator set up (as on Windows); the password goes no further
        // than the client.
        "vpn-connect" if msg.len() == 2 || msg.len() == 4 => {
            let (user, pw) = if msg.len() == 4 { (Some(msg[2].as_str()), Some(msg[3].as_str())) } else { (None, None) };
            let r = vpn::connect(&msg[1], user, pw);
            log(&format!("VPN {} connected for uid {uid}: {}", msg[1], match &r { Ok(_) => "ok".to_string(), Err(e) => e.clone() }));
            match r {
                Ok(t) => proto::send(&conn, &["ok", &t]).map_err(|e| e.to_string()),
                Err(e) => proto::send(&conn, &["error", &e]).map_err(|e| e.to_string()),
            }
        }
        "vpn-disconnect" if msg.len() == 2 => {
            let r = vpn::disconnect(&msg[1]);
            log(&format!("VPN {} disconnected for uid {uid}", msg[1]));
            match r {
                Ok(t) => proto::send(&conn, &["ok", &t]).map_err(|e| e.to_string()),
                Err(e) => proto::send(&conn, &["error", &e]).map_err(|e| e.to_string()),
            }
        }
        "vpn-status" => proto::send(&conn, &["ok", &vpn::status()]).map_err(|e| e.to_string()),
        "prompt-register" => secure::register(conn, uid, pid),
        "gamemode" if msg.len() == 2 || msg.len() == 3 => gamemode::start(&conn, &mut reader, uid, pid, &msg[1], msg.get(2).and_then(|p| p.parse().ok())),
        "gamemode-status" => gamemode::status(&conn),
        "vault-key" => keyring::key(&conn, uid, pid),
        "vault-unlock" => keyring::unlock(&conn, uid, pid),
        "vault-confirm" if msg.len() == 2 => keyring::confirm(&conn, uid, pid, &msg[1]),
        "request" if msg.len() >= 2 => request(&conn, &mut reader, uid, pid, &session, &msg[1..]),
        _ => proto::send(&conn, &["error", "unknown message"]).map_err(|e| e.to_string()),
    }
}

/// transom-login asks whether a name and password may sign in.
fn login(conn: &UnixStream, uid: u32, name: &str, pw: &str, tty: &str, kind: &str) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    if uid != 0 {
        log(&format!("sign-in check for '{name}' refused: asked by uid {uid}, not transom-login"));
        return reply(&["error", "only transom-login may check sign-ins"]);
    }
    let name = name.trim().to_ascii_lowercase();
    let acc = match load_accounts() {
        Ok(a) => a,
        Err(e) => {
            log(&format!("sign-in {name} on {tty}: refused: {e}"));
            return reply(&["error", "Sign-in is unavailable: the account file has a mistake. See the console messages."]);
        }
    };
    let key = format!("login:{name}");
    let _attempt = Attempt::begin(&key);
    if too_many(&key) {
        log(&format!("sign-in {name} on {tty}: refused: too many wrong passwords in the last minute"));
        return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
    }
    let Some(a) = acc.find(&name).filter(|a| a.role != Role::System) else {
        // Not a local account: a domain user, if this computer is in a
        // domain (R13, domain.rs). A local account of the same name always
        // wins, so a domain can't stand in for one.
        if transom_config::domain().joined() && acc.find(&name).is_none() {
            return domain_login(conn, &name, pw, tty, kind, &key);
        }
        log(&format!("sign-in {name} on {tty}: refused: no such account"));
        failed(&key);
        return reply(&["error", "Sign-in failed."]);
    };
    // The live account has no password: it signs in only at the computer
    // itself (docs/remote.md), never over remote desktop.
    if a.role == Role::Live && tty == "remote" {
        log(&format!("sign-in {name} on {tty}: refused: the live account can't sign in remotely"));
        failed(&key);
        return reply(&["error", "Sign-in failed."]);
    }
    // The Guest account (R13): no password, at the computer's desktop only.
    let guest = a.name == accounts::GUEST && a.uid == accounts::GUEST_UID;
    if guest && (tty == "remote" || kind != "desktop") {
        log(&format!("sign-in guest on {tty}: refused: the Guest account signs in only at the computer's desktop"));
        return reply(&["error", "The Guest account signs in only at the computer's sign-in screen."]);
    }
    let ok = match a.role {
        _ if guest => true,
        Role::Live => true,
        _ => stored_hash(&a.name).is_some_and(|h| password::verify(pw, &h)),
    };
    if !ok {
        let why = if stored_hash(&a.name).is_none() { "the account has no password set" } else { "wrong password" };
        log(&format!("sign-in {name} on {tty}: refused: {why}"));
        failed(&key);
        return reply(&["error", "Sign-in failed."]);
    }
    // A limited account never gets a shell (docs/accounts.md, Limited
    // accounts): only the desktop, at the computer or by remote desktop.
    if a.role == Role::Limited && kind != "desktop" {
        log(&format!("sign-in {name} on {tty}: refused: a limited account signs in only to the desktop"));
        return reply(&["error", "This account can sign in only to the desktop."]);
    }
    log(&format!("sign-in {name} on {tty}: ok ({})", a.role.word()));
    if a.role != Role::Live && !guest {
        keyring::signed_in(&a.name, a.uid, pw);
    }
    reply(&["ok", &a.name, &a.uid.to_string(), &a.gid.to_string(), &a.home, &a.shell, a.role.word()])
}

/// The kiosk's account signed in without a password (R13, [kiosk]).
fn kiosk_login(conn: &UnixStream, uid: u32, tty: &str) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    if uid != 0 {
        return reply(&["error", "only transom-login may start the kiosk"]);
    }
    let k = transom_config::kiosk();
    let acc = load_accounts()?;
    let Some(a) = k.account.as_deref().filter(|_| k.enabled).and_then(|n| acc.users.iter().find(|u| u.name == n)) else {
        log(&format!("kiosk on {tty}: refused: [kiosk] is off or names no local account"));
        return reply(&["error", "no kiosk"]);
    };
    if a.role.is_admin() {
        log(&format!("kiosk on {tty}: refused: {} is an administrator", a.name));
        return reply(&["error", "the kiosk account must not be an administrator"]);
    }
    log(&format!("kiosk sign-in {} on {tty}: ok ({})", a.name, a.role.word()));
    reply(&["ok", &a.name, &a.uid.to_string(), &a.gid.to_string(), &a.home, &a.shell, a.role.word()])
}

/// A domain user's sign-in (R13): winbind checks the password (online, or
/// from its cache); the role comes from their AD groups.
fn domain_login(conn: &UnixStream, name: &str, pw: &str, tty: &str, kind: &str, key: &str) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    match domain::logon(name, pw) {
        Ok(s) => {
            let u = &s.user;
            if u.role == Role::Limited && kind != "desktop" {
                log(&format!("sign-in {} (domain) on {tty}: refused: a limited account signs in only to the desktop", u.name));
                return reply(&["error", "This account can sign in only to the desktop."]);
            }
            log(&format!("sign-in {} (domain) on {tty}: ok ({}{})", u.name, u.role.word(), if s.cached { ", offline: no domain controller answered" } else { "" }));
            keyring::signed_in(&u.name, u.uid, pw);
            if let Some(h) = &s.home_share {
                let _ = std::fs::create_dir_all("/run/transom/domain-homes");
                let _ = std::fs::write(format!("/run/transom/domain-homes/{}", u.uid), format!("{h}\n"));
            }
            reply(&["ok", &u.name, &u.uid.to_string(), &u.gid.to_string(), &u.home, &u.shell, u.role.word()])
        }
        Err(e) => {
            let (shown, why) = domain::split_error(&e);
            log(&format!("sign-in {name} (domain) on {tty}: refused: {}", if why.is_empty() { shown } else { why }));
            failed(key);
            reply(&["error", shown])
        }
    }
}

/// Changing your own password needs your current one, not an administrator.
fn own_password(conn: &UnixStream, uid: u32, session: &Session, current: &str, new: &str) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    let acc = load_accounts().map_err(|e| {
        let _ = reply(&["error", &e]);
        e
    })?;
    let Some(me) = acc.by_uid(uid).filter(|a| a.role.is_user()) else {
        if accounts::domain_user(uid).is_some() {
            return reply(&["error", "A domain account's password is the domain's: change it on a Windows computer of your organisation (Ctrl+Alt+Del, Change a password), or ask IT."]);
        }
        log(&format!("password change by uid {uid} ({}): refused: not a user account", session.unit));
        return reply(&["error", "Only user accounts have passwords. In a live session, add an account first: transom admin account add NAME"]);
    };
    let key = format!("login:{}", me.name);
    let attempt = Attempt::begin(&key);
    if too_many(&key) {
        return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
    }
    if !stored_hash(&me.name).is_some_and(|h| password::verify(current, &h)) {
        log(&format!("password change for {} ({}): refused: wrong current password", me.name, session.unit));
        failed(&key);
        return reply(&["error", "The current password is wrong."]);
    }
    drop(attempt);
    if let Err(e) = password::check_new(new) {
        return reply(&["error", &e]);
    }
    match actions::change_own_password(&me.name, current, new) {
        Ok(()) => {
            log(&format!("password change for {} ({}): done", me.name, session.unit));
            reply(&["ok"])
        }
        Err(e) => {
            log(&format!("password change for {}: failed: {e}", me.name));
            reply(&["error", &e])
        }
    }
}

/// The lock screen checks its user's own password (nothing is changed).
fn check_own(conn: &UnixStream, uid: u32, session: &Session, pw: &str) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    let acc = load_accounts().map_err(|e| {
        let _ = reply(&["error", &e]);
        e
    })?;
    let Some(me) = acc.by_uid(uid) else {
        // A domain user's lock screen (R13).
        let Some(d) = accounts::domain_user(uid) else { return reply(&["error", "not a user account"]) };
        let key = format!("login:{}", d.name);
        let _attempt = Attempt::begin(&key);
        if too_many(&key) {
            return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
        }
        return match domain::logon(&d.name, pw) {
            Ok(_) => {
                log(&format!("unlock for {} (domain, {}): ok", d.name, session.unit));
                reply(&["ok"])
            }
            Err(e) => {
                log(&format!("unlock for {} (domain, {}): refused: {}", d.name, session.unit, domain::split_error(&e).1));
                failed(&key);
                reply(&["error", "The password is incorrect. Try again."])
            }
        };
    };
    // The live account and the Guest account have no password to unlock with.
    if me.role == Role::Live || (me.name == accounts::GUEST && me.uid == accounts::GUEST_UID) {
        return reply(&["ok"]);
    }
    let key = format!("login:{}", me.name);
    let _attempt = Attempt::begin(&key);
    if too_many(&key) {
        log(&format!("unlock for {} ({}): refused: too many wrong passwords in the last minute", me.name, session.unit));
        return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
    }
    if stored_hash(&me.name).is_some_and(|h| password::verify(pw, &h)) {
        log(&format!("unlock for {} ({}): ok", me.name, session.unit));
        reply(&["ok"])
    } else {
        log(&format!("unlock for {} ({}): refused: wrong password", me.name, session.unit));
        failed(&key);
        reply(&["error", "The password is incorrect. Try again."])
    }
}

enum Prompt {
    None(&'static str),
    Live,
    Own,
    Admin,
}

fn request(conn: &UnixStream, reader: &mut BufReader<UnixStream>, uid: u32, pid: i32, session: &Session, args: &[String]) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    let n = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    let acc = load_accounts();
    let caller = acc.as_ref().ok().and_then(|a| a.by_uid(uid)).map(|a| a.name.clone()).or_else(|| accounts::domain_user(uid).map(|d| d.name)).unwrap_or(format!("uid {uid}"));
    let place = format!("{}, {}", session.unit, if session.local { "at the computer" } else { "remote" });
    let action = match Action::parse(args) {
        Ok(a) => a,
        Err(e) => {
            log(&format!("request {n} from {caller} ({place}): refused: {}", clean(&e)));
            return reply(&["error", &e]);
        }
    };
    let what = action.describe();
    log(&format!("request {n} from {caller} ({place}): {what}"));

    let acc = match acc {
        Ok(a) => a,
        Err(e) if uid != 0 => {
            log(&format!("request {n}: refused: {e}"));
            return reply(&["error", &e]);
        }
        Err(_) => Accounts::load(Path::new(accounts::DEFAULTS), None).map_err(|e| e.to_string())?.0,
    };
    let me = acc.by_uid(uid).cloned();
    // A domain user mapped to administrator approves with their own
    // domain password, as a local administrator does (R13).
    let domain_admin = me.is_none() && accounts::domain_user(uid).is_some_and(|d| d.role == Role::Administrator);
    let prompt = if uid == 0 {
        Prompt::None("already administrator (root)")
    } else if action.is_power() && session.local {
        Prompt::None("switching off or restarting at the computer itself needs no password")
    } else if action.is_eject() && session.local {
        Prompt::None("ejecting or opening a drive at the computer itself needs no password, as on Windows")
    } else if action.is_wifi() && session.local {
        Prompt::None("saving a Wi-Fi network at the computer itself needs no password, as on Windows")
    } else if me.as_ref().is_some_and(|m| m.role == Role::Live) {
        Prompt::Live
    } else if me.as_ref().is_some_and(|m| m.role == Role::Administrator) || domain_admin {
        Prompt::Own
    } else {
        Prompt::Admin
    };

    let approver = match prompt {
        Prompt::None(why) => {
            // The client answers even when no password is needed, so nothing
            // (such as a shell's terminal) is sent before it is listening.
            reply(&["prompt", "none", &what])?;
            match proto::recv(reader).map_err(|e| e.to_string())? {
                Some(ans) if ans[0] == "approve" => {}
                _ => {
                    log(&format!("request {n}: cancelled"));
                    return Ok(());
                }
            }
            log(&format!("request {n}: approved: {why}"));
            caller.clone()
        }
        _ => {
            let key = format!("request:{caller}");
            let kind = match &prompt {
                Prompt::Live => "live",
                Prompt::Own => "self",
                _ => "admin",
            };
            // From inside a desktop session, the compositor asks (secure.rs).
            let ask = match secure::for_caller(uid, pid) {
                Some(desktop) => {
                    reply(&["prompt", "secure", &what])?;
                    log(&format!("request {n}: asked on the desktop's secure prompt"));
                    Some(desktop.ask(kind, &what, &caller, &secure::program_of(pid))?)
                }
                None => {
                    match &prompt {
                        Prompt::Live => reply(&["prompt", "live", &what])?,
                        Prompt::Own => reply(&["prompt", "self", &what, &caller])?,
                        _ => reply(&["prompt", "admin", &what])?,
                    }
                    None
                }
            };
            let mut approved = None;
            let mut last_why = String::new();
            for attempt in 0..3 {
                if too_many(&key) {
                    log(&format!("request {n}: refused: too many wrong passwords in the last minute"));
                    return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
                }
                let ans = match &ask {
                    Some(a) => a.answers.recv().ok(),
                    None => proto::recv(reader).map_err(|e| e.to_string())?,
                };
                let Some(ans) = ans else {
                    log(&format!("request {n}: cancelled"));
                    return Ok(());
                };
                if ans[0] == "cancel" || ans.len() < 3 {
                    log(&format!("request {n}: cancelled"));
                    return reply(&["error", "cancelled"]);
                }
                let _attempt = Attempt::begin(&key);
                if too_many(&key) {
                    log(&format!("request {n}: refused: too many wrong passwords in the last minute"));
                    return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
                }
                let (name, pw) = (ans[1].trim().to_ascii_lowercase(), &ans[2]);
                // Asked for the caller's own password: it is the caller's,
                // whatever name came with it (the desktop's prompt sent
                // none, and a name typed at the terminal may differ in case).
                let name = if matches!(prompt, Prompt::Own) { caller.clone() } else { name };
                let check = match &prompt {
                    Prompt::Live => Ok(caller.clone()),
                    _ => match acc.find(&name) {
                        Some(a) if a.role == Role::Administrator => {
                            if stored_hash(&a.name).is_some_and(|h| password::verify(pw, &h)) { Ok(a.name.clone()) } else { Err(format!("wrong password for {name}")) }
                        }
                        Some(a) if matches!(a.role, Role::Standard | Role::Limited) => Err(format!("{name} is not an administrator")),
                        // A domain administrator (R13), by their domain password.
                        None if transom_config::domain().joined() => match accounts::domain_user_named(&name) {
                            Some(d) if d.role == Role::Administrator => match domain::logon(&d.name, pw) {
                                Ok(_) => Ok(d.name.clone()),
                                Err(_) => Err(format!("wrong password for {name}")),
                            },
                            Some(_) => Err(format!("{name} is not an administrator")),
                            None => Err(format!("there is no administrator called {name}")),
                        },
                        _ => Err(format!("there is no administrator called {name}")),
                    },
                };
                match check {
                    Ok(who) => {
                        approved = Some(who);
                        break;
                    }
                    Err(why) => {
                        log(&format!("request {n}: refused: {why}"));
                        failed(&key);
                        match &ask {
                            Some(a) => a.refused(&capitalise(&why)),
                            // The third refusal is the final answer below: a
                            // "refused" first made the terminal ask a fourth
                            // time, into a closed connection ("Broken pipe").
                            None if attempt < 2 => reply(&["refused", &capitalise(&why)])?,
                            None => {}
                        }
                        last_why = why;
                    }
                }
            }
            // The prompt on screen closes.
            drop(ask);
            match approved {
                Some(who) => {
                    let how = if matches!(prompt, Prompt::Live) { " (live session, confirmed)" } else { "" };
                    log(&format!("request {n}: approved by {who}{how}"));
                    who
                }
                None => {
                    log(&format!("request {n}: refused after 3 attempts"));
                    return reply(&["error", &format!("{}. Not authorised.", capitalise(&last_why))]);
                }
            }
        }
    };

    let ctx = actions::Context { request: n, caller: caller.clone(), caller_uid: uid, caller_pid: pid, approver };
    match action.run(&ctx, conn) {
        Ok(text) => {
            log(&format!("request {n}: done{}", summary(&text)));
            reply(&["ok", &text])
        }
        Err(e) => {
            log(&format!("request {n}: failed: {e}"));
            reply(&["error", &e])
        }
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// The first line of a result, for the log. Service results are table rows
/// (name, state, process, ...), shown as "udevd starting (process 138)".
fn summary(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    if first.is_empty() {
        return String::new();
    }
    let f: Vec<&str> = first.split('\t').collect();
    if f.len() >= 3 {
        let pid = if f[2] == "-" { String::new() } else { format!(" (process {})", f[2]) };
        return format!(": {} {}{pid}", f[0], f[1]);
    }
    format!(": {first}")
}
