//! The sign-in keyring (Jalousie step J7, docs/browser.md): each person's
//! vault key, which Jalousie's password vault is encrypted with.
//!
//! The key is 32 random bytes, kept in passwords.ini beside the password's
//! hash (`vault = 1$<setting>$<ciphertext>$<tag>`), wrapped with key
//! material derived from the Transom password (yescrypt with a setting of
//! its own). Signing in opens it: authd holds the key in memory while the
//! person's desktop runs, and gives it only to Jalousie's browser process
//! in that desktop. Changing your own password wraps it again; an
//! administrator setting a new password for someone (a forgotten password)
//! drops it, so nobody can read the saved passwords afterwards (owner,
//! 2026-11-18). The live account has no password: its key is made when its
//! desktop starts and is never stored, so its saved passwords last until
//! shutdown.
//!
//! Messages (proto.rs), from Jalousie only:
//!
//!   vault-key                 -> ok <hex key> | locked
//!   vault-unlock              -> the secure prompt asks for the password,
//!                                then ok <hex key> | error <why>
//!   vault-confirm <what>      -> ok | error <why>: before showing, copying
//!                                or exporting a password. One confirmation
//!                                covers showing and copying for 5 minutes;
//!                                exporting always asks.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use transom_config::accounts::{self, Role};
use transom_config::{password, proto};

pub const JALOUSIE: &str = "/usr/lib/jalousie/jalousie";
/// A key opened by a sign-in waits this long for its desktop to start.
const PENDING: Duration = Duration::from_secs(180);
/// One confirmation covers showing and copying passwords for this long.
const CONFIRMED: Duration = Duration::from_secs(300);

pub type Key = [u8; 32];

struct Held {
    key: Key,
    /// Desktops of this person running now; the key goes with the last.
    desktops: usize,
    /// Opened by a sign-in whose desktop hasn't started yet.
    opened: Instant,
    confirmed: Option<Instant>,
}

static HELD: Mutex<Option<HashMap<u32, Held>>> = Mutex::new(None);

fn with_held<T>(f: impl FnOnce(&mut HashMap<u32, Held>) -> T) -> T {
    let mut g = HELD.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    // Keys opened by a sign-in that never started a desktop (a text
    // console) don't stay.
    map.retain(|_, h| h.desktops > 0 || h.opened.elapsed() < PENDING);
    f(map)
}

pub fn random_key() -> Result<Key, String> {
    let mut k = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut k)).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(k)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn sha(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn hmac(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..32 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    let inner = sha(&[&ipad, msg]);
    sha(&[&opad, &inner])
}

fn eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Encryption and authentication keys from a password and setting. Each
/// wrapping has a new random setting, so a pad is never used twice.
fn keys(pw: &str, setting: &str) -> Option<([u8; 32], [u8; 32])> {
    let m = password::derive(pw, setting)?;
    Some((sha(&[b"transom vault wrap\0", m.as_bytes()]), sha(&[b"transom vault check\0", m.as_bytes()])))
}

/// The stored form of `key`, wrapped with `pw`.
pub fn wrap(key: &Key, pw: &str) -> Result<String, String> {
    let setting = password::new_setting()?;
    let (pad, check) = keys(pw, &setting).ok_or("deriving the wrapping key failed")?;
    let ct: Vec<u8> = key.iter().zip(pad.iter()).map(|(a, b)| a ^ b).collect();
    let tag = hmac(&check, &[setting.as_bytes(), &ct].concat());
    // The setting has '$' in it: the fields are split from the right.
    Ok(format!("1${setting}${}${}", hex(&ct), hex(&tag)))
}

/// The key from its stored form, if `pw` is the password it was wrapped with.
pub fn unwrap(stored: &str, pw: &str) -> Option<Key> {
    let rest = stored.strip_prefix("1$")?;
    let mut parts = rest.rsplitn(3, '$');
    let tag = unhex(parts.next()?)?;
    let ct = unhex(parts.next()?)?;
    let setting = parts.next()?;
    if ct.len() != 32 {
        return None;
    }
    let (pad, check) = keys(pw, setting)?;
    if !eq(&hmac(&check, &[setting.as_bytes(), &ct].concat()), &tag) {
        return None;
    }
    let mut k = [0u8; 32];
    for i in 0..32 {
        k[i] = ct[i] ^ pad[i];
    }
    Some(k)
}

/// The stored vault entry of an account.
pub fn stored(name: &str) -> Option<String> {
    for file in [accounts::PASSWORDS, crate::actions::DOMAIN_VAULTS] {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        let Ok(doc) = transom_config::transom_ini::Document::parse(&text, file) else { continue };
        if let Some(v) = doc.value(name, "vault") {
            return Some(v.to_string());
        }
    }
    None
}

/// A sign-in with a password: opens the person's key, making one the first
/// time, and holds it until their desktop starts.
pub fn signed_in(name: &str, uid: u32, pw: &str) {
    let key = match stored(name) {
        Some(s) => match unwrap(&s, pw) {
            Some(k) => k,
            None => {
                crate::log(&format!("keyring: {name}'s vault key doesn't open with the password; a new one is made (saved passwords are lost)"));
                match new_key(name, pw) {
                    Ok(k) => k,
                    Err(e) => return crate::log(&format!("keyring: {name}: {e}")),
                }
            }
        },
        None => match new_key(name, pw) {
            Ok(k) => {
                crate::log(&format!("keyring: made {name}'s vault key"));
                k
            }
            Err(e) => return crate::log(&format!("keyring: {name}: {e}")),
        },
    };
    hold(uid, key);
}

fn new_key(name: &str, pw: &str) -> Result<Key, String> {
    let key = random_key()?;
    crate::actions::set_vault(name, Some(&wrap(&key, pw)?))?;
    Ok(key)
}

fn hold(uid: u32, key: Key) {
    with_held(|m| {
        let desktops = m.get(&uid).map_or(0, |h| h.desktops);
        m.insert(uid, Held { key, desktops, opened: Instant::now(), confirmed: None });
    });
}

/// A desktop of `uid` started (its compositor registered for the secure
/// prompt). The live account's key is made now.
pub fn desktop_started(uid: u32) {
    let live = crate::load_accounts().ok().and_then(|a| a.by_uid(uid).map(|x| x.role == Role::Live)).unwrap_or(false);
    with_held(|m| {
        if let Some(h) = m.get_mut(&uid) {
            h.desktops += 1;
        } else if live {
            if let Ok(key) = random_key() {
                m.insert(uid, Held { key, desktops: 1, opened: Instant::now(), confirmed: None });
            }
        }
    });
}

/// A desktop of `uid` ended: with the last, the key is forgotten.
pub fn desktop_ended(uid: u32) {
    with_held(|m| {
        if let Some(h) = m.get_mut(&uid) {
            h.desktops = h.desktops.saturating_sub(1);
            if h.desktops == 0 {
                m.remove(&uid);
                crate::log(&format!("keyring: the vault key of uid {uid} is closed (their desktop ended)"));
            }
        }
    });
}

/// The person's password changed: the key is wrapped with the new one in
/// the same write (`pw_text`, passwords.ini's new text).
pub fn rewrap(pw_text: &str, name: &str, current: &str, new: &str) -> Result<String, String> {
    let Some(s) = stored(name) else { return Ok(pw_text.to_string()) };
    match unwrap(&s, current) {
        Some(k) => transom_config::transom_ini::edit::set(pw_text, name, "vault", &wrap(&k, new)?),
        None => transom_config::transom_ini::edit::unset(pw_text, name, "vault"),
    }
}

/// An administrator set a new password for `uid`: the key held for them
/// goes too (the stored one went with the old password).
pub fn dropped(uid: u32) {
    with_held(|m| m.remove(&uid));
}

/// Why a caller isn't Jalousie's browser in its owner's desktop, if it isn't.
fn not_jalousie(uid: u32, pid: i32) -> Option<String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).unwrap_or_default();
    if exe != std::path::Path::new(JALOUSIE) {
        return Some(format!("{} is not {JALOUSIE}", exe.display()));
    }
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let args: Vec<String> = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let name = args.first().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).unwrap_or_default();
    if name != "jalousie" {
        return Some(format!("started as {name}, not jalousie"));
    }
    // Only the browser process, started with Jalousie's own arguments (pages,
    // an app): Chromium's switches could start a debugging port or another
    // program in its place.
    if let Some(a) = args.iter().skip(1).find(|a| a.starts_with('-') && !a.starts_with("--jalousie-app=")) {
        return Some(format!("started with {a}"));
    }
    let env = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    for var in env.split(|b| *b == 0) {
        for bad in [&b"LD_PRELOAD="[..], b"LD_AUDIT=", b"LD_LIBRARY_PATH="] {
            if var.starts_with(bad) {
                return Some(format!("started with {}", String::from_utf8_lossy(&bad[..bad.len() - 1])));
            }
        }
    }
    if crate::secure::for_caller(uid, pid).is_none() {
        return Some("not in its owner's desktop".into());
    }
    None
}

fn checked(conn: &UnixStream, uid: u32, pid: i32, what: &str) -> Result<bool, String> {
    match not_jalousie(uid, pid) {
        None => Ok(true),
        Some(why) => {
            crate::log(&format!("keyring: {what} by uid {uid} refused: {why}"));
            proto::send(conn, &["error", "only Jalousie may use the vault key"]).map_err(|e| e.to_string())?;
            Ok(false)
        }
    }
}

/// Browser processes confirmed on the secure prompt (pid, start time):
/// ones the desktop didn't start itself.
static VOUCHED: Mutex<Vec<(i32, u64)>> = Mutex::new(Vec::new());

/// When a process started (/proc/PID/stat), which with its pid names it
/// for good: a pid used again belongs to a later process.
fn start_time(pid: i32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    s.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// Whether the vault key may go to this browser without asking: one
/// started by the desktop itself (the start menu, the taskbar), or one
/// confirmed on the secure prompt. A Jalousie started any other way (a
/// link opened from another program) could have been started under that
/// program's control, as its program file is all the other checks see
/// (the maintainer's decision, 2026-11-24): it asks once.
fn trusted(uid: u32, pid: i32) -> bool {
    if crate::secure::started_by_desktop(uid, pid) {
        return true;
    }
    let Some(t) = start_time(pid) else { return false };
    let mut v = VOUCHED.lock().unwrap();
    v.retain(|(p, s)| start_time(*p) == Some(*s));
    v.contains(&(pid, t))
}

fn vouch(pid: i32) {
    if let Some(t) = start_time(pid) {
        VOUCHED.lock().unwrap().push((pid, t));
    }
}

pub fn key(conn: &UnixStream, uid: u32, pid: i32) -> Result<(), String> {
    if !checked(conn, uid, pid, "vault key")? {
        return Ok(());
    }
    if !trusted(uid, pid) {
        crate::log(&format!("keyring: vault key for process {pid} (uid {uid}): not started by the desktop, so it asks first (vault-unlock)"));
        return proto::send(conn, &["locked"]).map_err(|e| e.to_string());
    }
    let k = with_held(|m| m.get(&uid).map(|h| h.key));
    match k {
        Some(k) => proto::send(conn, &["ok", &hex(&k)]),
        None => proto::send(conn, &["locked"]),
    }
    .map_err(|e| e.to_string())
}

/// Asks on the secure prompt; `Ok(Some(password))` once the person's own
/// password (or, live, their confirmation) is given.
fn ask(uid: u32, pid: i32, what: &str) -> Result<Result<String, String>, String> {
    let acc = crate::load_accounts()?;
    let Some(me) = acc.by_uid(uid).cloned() else { return Ok(Err("not a user account".into())) };
    let Some(desktop) = crate::secure::for_caller(uid, pid) else { return Ok(Err("not in a desktop".into())) };
    let kind = if me.role == Role::Live { "live" } else { "self" };
    // Nothing changes on the system: the prompt only checks it is you.
    let a = desktop.ask_with(kind, what, &me.name, &crate::secure::program_of(pid), Some("Confirm it's you"))?;
    let key = format!("login:{}", me.name);
    for _ in 0..3 {
        if crate::too_many(&key) {
            return Ok(Err("Too many wrong passwords. Wait a minute and try again.".into()));
        }
        let Ok(ans) = a.answers.recv() else { return Ok(Err("cancelled".into())) };
        if ans[0] == "cancel" || ans.len() < 3 {
            return Ok(Err("cancelled".into()));
        }
        let _attempt = crate::Attempt::begin(&key);
        if crate::too_many(&key) {
            return Ok(Err("Too many wrong passwords. Wait a minute and try again.".into()));
        }
        if me.role == Role::Live {
            return Ok(Ok(String::new()));
        }
        if crate::stored_hash(&me.name).is_some_and(|h| password::verify(&ans[2], &h)) {
            return Ok(Ok(ans[2].clone()));
        }
        crate::failed(&key);
        a.refused("The password is incorrect. Try again.");
    }
    Ok(Err("Not authorised.".into()))
}

pub fn unlock(conn: &UnixStream, uid: u32, pid: i32) -> Result<(), String> {
    if !checked(conn, uid, pid, "vault unlock")? {
        return Ok(());
    }
    if let Some(k) = with_held(|m| m.get(&uid).map(|h| h.key)) {
        if !trusted(uid, pid) {
            match ask(uid, pid, "Let this browser window use your saved passwords")? {
                Ok(_) => {
                    vouch(pid);
                    crate::log(&format!("keyring: process {pid} (uid {uid}) confirmed on the secure prompt"));
                }
                Err(why) => return proto::send(conn, &["error", &why]).map_err(|e| e.to_string()),
            }
        }
        return proto::send(conn, &["ok", &hex(&k)]).map_err(|e| e.to_string());
    }
    crate::log(&format!("keyring: uid {uid} asked to open their vault key (on the desktop's secure prompt)"));
    let pw = match ask(uid, pid, "Open your saved passwords")? {
        Ok(pw) => pw,
        Err(why) => {
            crate::log(&format!("keyring: opening the vault key of uid {uid}: {why}"));
            return proto::send(conn, &["error", &why]).map_err(|e| e.to_string());
        }
    };
    let acc = crate::load_accounts()?;
    let name = acc.by_uid(uid).map(|a| a.name.clone()).unwrap_or_default();
    if acc.by_uid(uid).is_some_and(|a| a.role == Role::Live) {
        desktop_started(uid);
    } else {
        signed_in(&name, uid, &pw);
    }
    // The desktop it was opened from counts as started.
    with_held(|m| {
        if let Some(h) = m.get_mut(&uid) {
            h.desktops = h.desktops.max(1);
            h.confirmed = Some(Instant::now());
        }
    });
    crate::log(&format!("keyring: the vault key of {name} is open"));
    vouch(pid);
    match with_held(|m| m.get(&uid).map(|h| h.key)) {
        Some(k) => proto::send(conn, &["ok", &hex(&k)]),
        None => proto::send(conn, &["error", "the vault key couldn't be opened"]),
    }
    .map_err(|e| e.to_string())
}

pub fn confirm(conn: &UnixStream, uid: u32, pid: i32, what: &str) -> Result<(), String> {
    if !checked(conn, uid, pid, "vault confirmation")? {
        return Ok(());
    }
    let (text, always) = match what {
        "show" => ("Show a saved password", false),
        "copy" => ("Copy a saved password", false),
        "export" => ("Export all your saved passwords to a file", true),
        _ => return proto::send(conn, &["error", "unknown confirmation"]).map_err(|e| e.to_string()),
    };
    let recent = with_held(|m| m.get(&uid).and_then(|h| h.confirmed).is_some_and(|t| t.elapsed() < CONFIRMED));
    if recent && !always {
        crate::log(&format!("keyring: uid {uid}: {}: ok (confirmed in the last 5 minutes)", text.to_lowercase()));
        return proto::send(conn, &["ok"]).map_err(|e| e.to_string());
    }
    match ask(uid, pid, text)? {
        Ok(_) => {
            with_held(|m| {
                if let Some(h) = m.get_mut(&uid) {
                    h.confirmed = Some(Instant::now());
                }
            });
            crate::log(&format!("keyring: uid {uid}: {}: confirmed on the secure prompt", text.to_lowercase()));
            proto::send(conn, &["ok"])
        }
        Err(why) => {
            crate::log(&format!("keyring: uid {uid}: {}: {why}", text.to_lowercase()));
            proto::send(conn, &["error", &why])
        }
    }
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_and_unwrap() {
        let k = random_key().unwrap();
        let s = wrap(&k, "correct horse").unwrap();
        assert!(s.starts_with("1$$y$"));
        assert_eq!(unwrap(&s, "correct horse"), Some(k));
        assert_eq!(unwrap(&s, "wrong horse"), None);
        // Each wrapping is different.
        assert_ne!(wrap(&k, "correct horse").unwrap(), s);
        // A changed byte is noticed.
        let mut bad = s.clone().into_bytes();
        let i = bad.len() - 70;
        bad[i] = if bad[i] == b'0' { b'1' } else { b'0' };
        assert_eq!(unwrap(&String::from_utf8(bad).unwrap(), "correct horse"), None);
    }

    #[test]
    fn hmac_known_answer() {
        // Computed with Python's hmac module.
        let k = [7u8; 32];
        assert_eq!(hex(&hmac(&k, b"transom")), "a73b2877bc7ae7edb32586b57d137e1ce1bea13b960b760d4719d9413a64014f");
    }
}
