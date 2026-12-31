//! The recovery key and starting over (R15, docs/accounts.md).
//!
//! A recovery key is 48 digits in eight groups of six, as BitLocker's: made
//! at installation (or again in Settings) and shown once; only its yescrypt
//! hash is kept, in /config/recovery.ini (root's alone). At the sign-in
//! screen, *Forgot password* takes it with an account's name and a new
//! password: the account gets that password, as an administrator setting
//! it would (its saved passwords can't be read any more). Wrong keys count
//! towards one limit for every account.
//!
//! Start over is staged here for transom-init (main.rs, start_over), which
//! removes everything on the data disk at the next start.

use crate::{load_accounts, log};
use std::fs;
use std::io::Read;
use std::path::Path;
use transom_config::accounts::{self, Role};
use transom_config::password;

pub const RECOVERY: &str = "/config/recovery.ini";
/// Where a start over is staged (transom-init reads it).
pub const START_OVER: &str = "/data/start-over";

/// A new key: 48 random digits, in groups of six.
pub fn generate() -> Result<String, String> {
    let mut f = fs::File::open("/dev/urandom").map_err(|e| format!("/dev/urandom: {e}"))?;
    let mut groups = Vec::new();
    while groups.len() < 8 {
        let mut b = [0u8; 4];
        f.read_exact(&mut b).map_err(|e| e.to_string())?;
        let v = u32::from_le_bytes(b);
        // Rejection keeps every group equally likely.
        if v >= 4_294_000_000 {
            continue;
        }
        groups.push(format!("{:06}", v % 1_000_000));
    }
    Ok(groups.join("-"))
}

/// The digits typed, whatever separates them.
pub fn normalise(key: &str) -> String {
    key.chars().filter(|c| c.is_ascii_digit()).collect()
}

/// The recovery file's text for a key.
pub fn file_text(key: &str) -> Result<String, String> {
    Ok(format!(
        "; The recovery key's hash (docs/accounts.md, Forgot password). The key itself\n; is kept nowhere on this computer.\n[recovery]\nkey = {}\nmade = {}\n",
        password::hash(&normalise(key))?,
        accounts::today()
    ))
}

/// Keeps a new key's hash (replacing the old key).
pub fn store(key: &str) -> Result<(), String> {
    crate::actions::write_file(RECOVERY, &file_text(key)?, 0o600)
}

fn stored() -> Option<String> {
    let text = fs::read_to_string(RECOVERY).ok()?;
    text.lines().find_map(|l| l.trim().strip_prefix("key").map(|r| r.trim_start().trim_start_matches('=').trim().to_string())).filter(|h| !h.is_empty())
}

/// Whether a key is set, and the day it was made (days since 1970).
pub fn made() -> Option<u64> {
    stored()?;
    let text = fs::read_to_string(RECOVERY).ok()?;
    text.lines().find_map(|l| l.trim().strip_prefix("made").map(|r| r.trim_start().trim_start_matches('=').trim().parse().unwrap_or(0)))
}

pub fn check(key: &str) -> bool {
    let k = normalise(key);
    k.len() == 48 && stored().is_some_and(|h| password::verify(&k, &h))
}

/// `recover NAME KEY NEW-PASSWORD TTY`, from transom-login (the sign-in
/// screen's Forgot password): the reply is `ok` or `error TEXT`.
pub fn recover(uid: u32, name: &str, key: &str, new: &str, tty: &str) -> Result<String, String> {
    if uid != 0 {
        log(&format!("recovery for '{name}' refused: asked by uid {uid}, not transom-login"));
        return Err("only the sign-in screen may use the recovery key".into());
    }
    let name = name.trim().to_ascii_lowercase();
    // One limit for every account: guessing keys across names counts too.
    let limit = "recovery-key";
    let _attempt = crate::Attempt::begin(limit);
    if crate::too_many(limit) {
        log(&format!("recovery for {name} on {tty}: refused: too many wrong keys in the last minute"));
        return Err("Too many wrong recovery keys. Wait a minute and try again.".into());
    }
    if stored().is_none() {
        log(&format!("recovery for {name} on {tty}: refused: this computer has no recovery key"));
        return Err("This computer has no recovery key. Use Reset a password on the Transom USB stick instead.".into());
    }
    let acc = load_accounts()?;
    let a = acc.find(&name).filter(|a| !matches!(a.role, Role::System | Role::Live) && a.name != accounts::GUEST).cloned();
    if !check(key) {
        log(&format!("recovery for {name} on {tty}: refused: wrong recovery key"));
        crate::failed(limit);
        return Err("That recovery key isn't right.".into());
    }
    let Some(a) = a else {
        log(&format!("recovery for {name} on {tty}: refused: no such account"));
        return Err(format!("There is no account '{name}' on this computer."));
    };
    password::check_new(new)?;
    crate::actions::set_password(&a.name, new)?;
    log(&format!("{}'s password was reset with the recovery key at {tty} (their saved passwords can't be read any more)", a.name));
    Ok(format!("{}'s password is changed. Sign in with the new one.", a.name))
}

/// `first-start`, from transom-login: the administrator of a system made to
/// be copied who has no password yet ("" when there is none to give).
/// `first-start NEW-PASSWORD TTY` gives it: once, and only then, as the
/// person at the console of a new copy is its owner.
pub fn first_start(uid: u32, new: Option<(&str, &str)>) -> Result<String, String> {
    if uid != 0 {
        return Err("only the sign-in at the console may ask this".into());
    }
    match new {
        None => Ok(first_start_name()?.unwrap_or_default()),
        Some((new, tty)) => choose_first(new, &format!("at {tty}")),
    }
}

/// The administrator still waiting for a first password, if any.
pub fn first_start_name() -> Result<Option<String>, String> {
    let passwords = accounts::load_passwords(Path::new(accounts::PASSWORDS)).map_err(|e| e.to_string())?;
    Ok(accounts::first_start(&load_accounts()?, &passwords))
}

/// Gives the waiting administrator its first password, once: at the console
/// (above) or from the product's page with the setup code (setup.rs),
/// whichever comes first. `how` is for the log.
pub fn choose_first(new: &str, how: &str) -> Result<String, String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let name = first_start_name()?.ok_or("The password has been chosen already.")?;
    password::check_new(new)?;
    crate::actions::set_password(&name, new)?;
    fs::remove_file(accounts::FIRST_START).map_err(|e| format!("{}: {e}", accounts::FIRST_START))?;
    log(&format!("first start: {name}'s password was chosen {how}"));
    Ok(name)
}

/// Stages a start over (Settings, an administrator approved it): the new
/// first administrator, and this computer's name, time zone, keyboard and
/// profile kept. transom-init does the rest at the next start.
pub fn stage_start_over(name: &str, full_name: &str, pw: &str) -> Result<String, String> {
    if !Path::new("/data/config").exists() {
        return Err("this computer keeps nothing on a data disk (a live session): there is nothing to start over".into());
    }
    let config = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).map_err(|e| e.to_string())?.config;
    let sys = &config.system;
    let server = !config.desktop.enabled;
    let profile = if server { "server" } else { "desktop" };
    let setup = crate::install::Setup::new(&sys.hostname, profile, name, full_name, pw, "")?.region(&sys.timezone, &sys.keyboard)?;
    let (acc, pwfile) = setup.accounts()?;
    let _ = fs::remove_dir_all(START_OVER);
    fs::create_dir_all(START_OVER).map_err(|e| format!("{START_OVER}: {e}"))?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(START_OVER, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    let dir = Path::new(START_OVER);
    let write = |f: &str, t: &str, mode: u32| crate::actions::write_file(&dir.join(f).to_string_lossy(), t, mode);
    write("system.ini", &setup.system_ini(), 0o644)?;
    write("accounts.ini", &acc, 0o644)?;
    write("passwords.ini", &pwfile, 0o600)?;
    write("ready", "", 0o600)?;
    unsafe { libc::sync() };
    log(&format!("start over staged: everything on the data disk goes at the next start; the new first administrator is {name}"));
    Ok("Transom restarts and removes everything; then sign in with the new account.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_look_like_bitlockers() {
        let k = generate().unwrap();
        assert_eq!(k.len(), 8 * 6 + 7);
        assert!(k.split('-').all(|g| g.len() == 6 && g.chars().all(|c| c.is_ascii_digit())));
        assert_ne!(k, generate().unwrap());
        assert_eq!(normalise("123456 - 654321\n"), "123456654321");
    }
}
