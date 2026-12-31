//! Domain sign-in (R13, docs/accounts.md, Domain accounts): a domain user's
//! password is checked by Samba's winbind, through libwbclient (loaded when
//! first needed, so authd runs on a computer never in a domain without it).
//! wbcLogonUser does what pam_winbind does on other systems: Kerberos
//! sign-in to a domain controller (its ticket left in /tmp/krb5cc_UID for
//! network shares), and with offline sign-in on, the last good password
//! when no domain controller answers. The role comes from the person's AD
//! groups and `[domain]` (transom_config::accounts::domain_user).
//!
//! Joining and leaving the domain run Samba's `net ads`, the domain
//! administrator's password given in a root-only credentials file,
//! never in its arguments or environment.

use std::ffi::{c_char, c_void, CStr, CString};
use std::io::Write;
use std::process::{Command, Stdio};
use transom_config::accounts::{self, DomainUser};

#[repr(C)]
struct Blob {
    data: *mut u8,
    length: usize,
}

#[repr(C)]
struct NamedBlob {
    name: *const c_char,
    flags: u32,
    blob: Blob,
}

#[repr(C)]
struct LogonParams {
    username: *const c_char,
    password: *const c_char,
    num_blobs: usize,
    blobs: *mut NamedBlob,
}

#[repr(C)]
struct AuthUserInfo {
    user_flags: u32,
    account_name: *mut c_char,
    user_principal: *mut c_char,
    full_name: *mut c_char,
    domain_name: *mut c_char,
    dns_domain_name: *mut c_char,
    acct_flags: u32,
    user_session_key: [u8; 16],
    lm_session_key: [u8; 8],
    logon_count: u16,
    bad_password_count: u16,
    logon_time: u64,
    logoff_time: u64,
    kickoff_time: u64,
    pass_last_set_time: u64,
    pass_can_change_time: u64,
    pass_must_change_time: u64,
    logon_server: *mut c_char,
    logon_script: *mut c_char,
    profile_path: *mut c_char,
    home_directory: *mut c_char,
    home_drive: *mut c_char,
    num_sids: u32,
    sids: *mut c_void,
}

#[repr(C)]
struct LogonInfo {
    info: *mut AuthUserInfo,
    num_blobs: usize,
    blobs: *mut NamedBlob,
}

#[repr(C)]
struct AuthErrorInfo {
    nt_status: u32,
    nt_string: *mut c_char,
    pam_error: i32,
    display_string: *mut c_char,
    authoritative: u8,
}

type LogonFn = unsafe extern "C" fn(*const LogonParams, *mut *mut LogonInfo, *mut *mut AuthErrorInfo, *mut *mut c_void) -> i32;
type FreeFn = unsafe extern "C" fn(*mut c_void);

const WBC_ERR_SUCCESS: i32 = 0;
const WBC_ERR_WINBIND_NOT_AVAILABLE: i32 = 6;
const WBC_ERR_AUTH_ERROR: i32 = 10;
const WBC_ERR_UNKNOWN_USER: i32 = 11;
const WBFLAG_PAM_INFO3_TEXT: u32 = 0x0002;
const WBFLAG_PAM_CONTACT_TRUSTDOM: u32 = 0x0010;
const WBFLAG_PAM_KRB5: u32 = 0x1000;
const WBFLAG_PAM_FALLBACK_AFTER_KRB5: u32 = 0x2000;
const WBFLAG_PAM_CACHED_LOGIN: u32 = 0x4000;
const WBC_AUTH_USER_INFO_CACHED_ACCOUNT: u32 = 0x0004;

fn lib() -> Result<(LogonFn, FreeFn), String> {
    static LIB: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    let found = LIB.get_or_init(|| unsafe {
        let h = libc::dlopen(c"libwbclient.so.0".as_ptr(), libc::RTLD_NOW);
        if h.is_null() {
            return None;
        }
        let logon = libc::dlsym(h, c"wbcLogonUser".as_ptr());
        let free = libc::dlsym(h, c"wbcFreeMemory".as_ptr());
        (!logon.is_null() && !free.is_null()).then_some((logon as usize, free as usize))
    });
    match found {
        Some((l, f)) => Ok(unsafe { (std::mem::transmute::<usize, LogonFn>(*l), std::mem::transmute::<usize, FreeFn>(*f)) }),
        None => Err("the domain sign-in library (libwbclient) isn't available".into()),
    }
}

/// A domain sign-in that worked.
pub struct Signed {
    pub user: DomainUser,
    /// Checked against winbind's cache: no domain controller answered.
    pub cached: bool,
    /// The person's AD home folder share (`\\server\share\name`), if any.
    pub home_share: Option<String>,
}

/// Checks a domain user's password (and, online, gets their Kerberos
/// ticket). The error is what the person may be told.
pub fn logon(name: &str, password: &str) -> Result<Signed, String> {
    let domain = transom_config::domain();
    if !domain.joined() {
        return Err("Sign-in failed.".into());
    }
    let user = accounts::domain_user_named(name).ok_or("Sign-in failed.")?;
    let (logon, free) = lib()?;
    let uname = CString::new(user.name.clone()).map_err(|_| "Sign-in failed.")?;
    let pw = CString::new(password).map_err(|_| "Sign-in failed.")?;
    let mut flags: u32 = WBFLAG_PAM_INFO3_TEXT | WBFLAG_PAM_CONTACT_TRUSTDOM | WBFLAG_PAM_KRB5 | WBFLAG_PAM_FALLBACK_AFTER_KRB5;
    if domain.offline {
        flags |= WBFLAG_PAM_CACHED_LOGIN;
    }
    let mut uid = user.uid;
    let mut cc = *b"FILE\0";
    let mut blobs = [
        NamedBlob { name: c"flags".as_ptr(), flags: 0, blob: Blob { data: (&mut flags as *mut u32).cast(), length: 4 } },
        NamedBlob { name: c"user_uid".as_ptr(), flags: 0, blob: Blob { data: (&mut uid as *mut u32).cast(), length: 4 } },
        NamedBlob { name: c"krb5_cc_type".as_ptr(), flags: 0, blob: Blob { data: cc.as_mut_ptr(), length: cc.len() } },
    ];
    let params = LogonParams { username: uname.as_ptr(), password: pw.as_ptr(), num_blobs: blobs.len(), blobs: blobs.as_mut_ptr() };
    let mut info: *mut LogonInfo = std::ptr::null_mut();
    let mut err: *mut AuthErrorInfo = std::ptr::null_mut();
    let mut policy: *mut c_void = std::ptr::null_mut();
    let r = unsafe { logon(&params, &mut info, &mut err, &mut policy) };
    let text = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    let result = match r {
        WBC_ERR_SUCCESS => {
            let (cached, home_share) = if info.is_null() || unsafe { (*info).info.is_null() } {
                (false, None)
            } else {
                let i = unsafe { &*(*info).info };
                (i.user_flags & WBC_AUTH_USER_INFO_CACHED_ACCOUNT != 0, Some(text(i.home_directory)).filter(|h| h.starts_with("\\\\")))
            };
            Ok(Signed { user: user.clone(), cached, home_share })
        }
        WBC_ERR_AUTH_ERROR => {
            let status = if err.is_null() { String::new() } else { text(unsafe { (*err).nt_string }) };
            Err(match status.as_str() {
                "NT_STATUS_PASSWORD_EXPIRED" | "NT_STATUS_PASSWORD_MUST_CHANGE" => "Your domain password has expired. Change it on a Windows computer of your organisation, or ask IT.".to_string(),
                "NT_STATUS_ACCOUNT_LOCKED_OUT" => "Your domain account is locked. Ask IT to unlock it.".into(),
                "NT_STATUS_ACCOUNT_DISABLED" | "NT_STATUS_ACCOUNT_EXPIRED" => "Your domain account is disabled. Ask IT.".into(),
                "NT_STATUS_NO_LOGON_SERVERS" | "NT_STATUS_IO_TIMEOUT" => "No domain controller answered, and this account hasn't signed in here before.".into(),
                _ => format!("Sign-in failed.\u{1}{status}"),
            })
        }
        WBC_ERR_WINBIND_NOT_AVAILABLE => Err("Domain sign-in isn't running (the winbind service).".into()),
        WBC_ERR_UNKNOWN_USER => Err("Sign-in failed.".into()),
        other => Err(format!("Sign-in failed.\u{1}wbcLogonUser error {other}")),
    };
    unsafe {
        for p in [info as *mut c_void, err as *mut c_void, policy] {
            if !p.is_null() {
                free(p);
            }
        }
    }
    result
}

/// What a domain sign-in error tells the person, and what goes in the log
/// (the NT status, after \u{1}).
pub fn split_error(e: &str) -> (&str, &str) {
    e.split_once('\u{1}').unwrap_or((e, ""))
}

/// Runs Samba's `net` as a domain administrator: their name and password in
/// a credentials file only root can read (`-A`; `net` reads a password
/// descriptor more than once, and a password in its arguments would show
/// in the process list), deleted as soon as `net` has finished.
fn net(args: &[&str], user: &str, password: &str) -> Result<String, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = "/run/transom/authd";
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let path = format!("{dir}/net-credentials-{}", std::process::id());
    let (name, domain) = match user.split_once('\\') {
        Some((d, n)) => (n, Some(d)),
        None => (user, None),
    };
    let mut text = format!("username = {name}\npassword = {password}\n");
    if let Some(d) = domain {
        text.push_str(&format!("domain = {d}\n"));
    }
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("{path}: {e}"))?;
    let out = Command::new("/usr/bin/net").args(args).arg("-A").arg(&path).stdin(Stdio::null()).output();
    let _ = std::fs::remove_file(&path);
    let out = out.map_err(|e| format!("net: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("net failed").to_string())
    }
}

/// The domain's NetBIOS name, asked of a domain controller (CLDAP) before
/// joining: `net ads lookup` with only the realm known.
pub fn workgroup_of(name: &str) -> Result<String, String> {
    let conf = std::env::temp_dir().join("transom-domain-lookup.conf");
    let guess = name.split('.').next().unwrap_or("WORKGROUP").to_ascii_uppercase();
    std::fs::write(&conf, format!("[global]\n\tworkgroup = {guess}\n\trealm = {}\n\tsecurity = ads\n\tdisable netbios = yes\n", name.to_ascii_uppercase())).map_err(|e| e.to_string())?;
    let out = Command::new("/usr/bin/net").args(["ads", "lookup", "--configfile"]).arg(&conf).stdin(Stdio::null()).output().map_err(|e| format!("net: {e}"))?;
    let _ = std::fs::remove_file(&conf);
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .find_map(|l| l.strip_prefix("Pre-Win2k Domain:").map(|w| w.trim().to_string()))
        .filter(|w| !w.is_empty())
        .ok_or_else(|| format!("no domain controller for {name} answered (is this computer's DNS server the domain's?)"))
}

/// Joins the domain (its settings already written and generated).
pub fn join(user: &str, password: &str) -> Result<String, String> {
    net(&["ads", "join", "--configfile=/run/transom/generated/smb.conf"], user, password)
}

/// Leaves it (the computer's account is removed from the domain).
pub fn leave(user: &str, password: &str) -> Result<String, String> {
    net(&["ads", "leave", "--configfile=/run/transom/generated/smb.conf"], user, password)
}
