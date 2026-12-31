//! Sharing passwords (docs/roles.md, File sharing): `transom sharing on`
//! sets the caller's, `off` removes it, `status` says whether there is one.
//! The caller proves who they are with their Transom password, and the
//! sharing password may not be that password: Samba keeps it as an NT
//! hash, which is weaker (transom_config::sharing).

use crate::{Session, failed, load_accounts, log, stored_hash, too_many};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use transom_config::generate::SHARING_PASSWORDS;
use transom_config::{password, proto, sharing};

static FILE: Mutex<()> = Mutex::new(());

fn read() -> String {
    fs::read_to_string(SHARING_PASSWORDS).unwrap_or_default()
}

/// Writes the file whole (root only), through a new file renamed over it.
fn write(text: &str) -> Result<(), String> {
    let dir = std::path::Path::new(SHARING_PASSWORDS).parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    let tmp = format!("{SHARING_PASSWORDS}.new");
    fs::write(&tmp, text).map_err(|e| format!("{tmp}: {e}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    fs::rename(&tmp, SHARING_PASSWORDS).map_err(|e| format!("{SHARING_PASSWORDS}: {e}"))
}

/// Removes a person's sharing password (their account is going).
pub fn forget(name: &str) {
    let _l = FILE.lock().unwrap();
    let t = read();
    if sharing::has(&t, name) {
        let _ = write(&sharing::with(&t, name, None));
    }
}

pub fn handle(conn: &UnixStream, uid: u32, session: &Session, msg: &[String]) -> Result<(), String> {
    let reply = |fields: &[&str]| proto::send(conn, fields).map_err(|e| e.to_string());
    let acc = match load_accounts() {
        Ok(a) => a,
        Err(e) => return reply(&["error", &e]),
    };
    let Some(me) = acc.by_uid(uid).filter(|a| a.role.is_user()) else {
        return reply(&["error", "Only user accounts can share their folder. In a live session, add an account first: transom admin account add NAME (the Public folder is shared without one)."]);
    };
    let name = me.name.clone();
    match (msg[0].as_str(), msg.len()) {
        ("sharing-status", 1) => reply(&["ok", if sharing::has(&read(), &name) { "on" } else { "off" }]),
        ("sharing-off", 1) => {
            let _l = FILE.lock().unwrap();
            let t = read();
            if !sharing::has(&t, &name) {
                return reply(&["ok", "Your folder wasn't shared."]);
            }
            write(&sharing::with(&t, &name, None))?;
            log(&format!("sharing for {name} ({}): off", session.unit));
            reply(&["ok", "Your folder is no longer shared; your sharing password is gone."])
        }
        ("sharing-on", 3) => {
            let (current, new) = (&msg[1], &msg[2]);
            let key = format!("login:{name}");
            let _attempt = crate::Attempt::begin(&key);
            if too_many(&key) {
                return reply(&["error", "Too many wrong passwords. Wait a minute and try again."]);
            }
            let stored = stored_hash(&name);
            if !stored.as_deref().is_some_and(|h| password::verify(current, h)) {
                log(&format!("sharing for {name} ({}): refused: wrong Transom password", session.unit));
                failed(&key);
                return reply(&["error", "Your Transom password is wrong."]);
            }
            if let Err(e) = password::check_new(new) {
                return reply(&["error", &e]);
            }
            if new == current {
                return reply(&["error", "The sharing password must be different from your Transom password: Windows file sharing keeps it in a weaker form."]);
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _l = FILE.lock().unwrap();
            write(&sharing::with(&read(), &name, Some(&sharing::line(&name, me.uid, new, now))))?;
            log(&format!("sharing for {name} ({}): on (sharing password set)", session.unit));
            reply(&["ok", &format!("Your folder is shared as \\\\{}\\{name} while file sharing is on. Sign in to it from Windows as {name} with your sharing password.", transom_config::Config::load(std::path::Path::new(transom_config::DEFAULTS), Some(std::path::Path::new(transom_config::OVERRIDES))).map(|l| transom_config::generate::network_name(&l.config)).unwrap_or_else(|_| "TRANSOM".into()))])
        }
        _ => reply(&["error", "unknown message"]),
    }
}
