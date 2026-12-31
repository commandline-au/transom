//! Password hashing through libxcrypt (yescrypt, `$y$`), the same scheme and
//! library OpenSSH uses to check /etc/shadow.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_ulong, c_void};

#[link(name = "crypt")]
unsafe extern "C" {
    fn crypt_rn(phrase: *const c_char, setting: *const c_char, data: *mut c_void, size: c_int) -> *mut c_char;
    fn crypt_gensalt_rn(prefix: *const c_char, count: c_ulong, rbytes: *const c_char, nrbytes: c_int, output: *mut c_char, size: c_int) -> *mut c_char;
}

/// Size of libxcrypt's struct crypt_data.
const DATA_SIZE: usize = 32768;

fn crypt(phrase: &str, setting: &str) -> Option<String> {
    let p = CString::new(phrase).ok()?;
    let s = CString::new(setting).ok()?;
    let mut data = vec![0u8; DATA_SIZE];
    let r = unsafe { crypt_rn(p.as_ptr(), s.as_ptr(), data.as_mut_ptr().cast(), DATA_SIZE as c_int) };
    let out = (!r.is_null()).then(|| unsafe { CStr::from_ptr(r) }.to_string_lossy().into_owned());
    data.iter_mut().for_each(|b| *b = 0);
    out.filter(|h| h.starts_with('$'))
}

/// A new yescrypt hash of `password` with a random salt.
pub fn hash(password: &str) -> Result<String, String> {
    let setting = new_setting()?;
    crypt(password, &setting).ok_or_else(|| "hashing the password failed".to_string())
}

/// A new yescrypt setting (the scheme, its cost and a random salt).
pub fn new_setting() -> Result<String, String> {
    let prefix = CString::new("$y$").unwrap();
    let mut salt = vec![0 as c_char; 128];
    let r = unsafe { crypt_gensalt_rn(prefix.as_ptr(), 0, std::ptr::null(), 0, salt.as_mut_ptr(), salt.len() as c_int) };
    if r.is_null() {
        return Err(format!("making a salt failed: {}", std::io::Error::last_os_error()));
    }
    Ok(unsafe { CStr::from_ptr(salt.as_ptr()) }.to_string_lossy().into_owned())
}

/// Key material from `password` and a setting (from `new_setting`): the
/// hash part of yescrypt's result, 256 bits as text. The same password
/// and setting always give the same material (the keyring's wrapping key).
pub fn derive(password: &str, setting: &str) -> Option<String> {
    let h = crypt(password, setting)?;
    h.rsplit('$').next().filter(|t| t.len() >= 40).map(str::to_string)
}

/// Whether `password` matches a stored hash. Locked hashes (`!`, `*`) never match.
pub fn verify(password: &str, stored: &str) -> bool {
    if !stored.starts_with('$') {
        return false;
    }
    match crypt(password, stored) {
        Some(h) => constant_time_eq(h.as_bytes(), stored.as_bytes()),
        None => false,
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The rule for new passwords: at least 8 characters. Kept short and plain on
/// purpose; a long passphrase is better than a complex short one.
pub fn check_new(password: &str) -> Result<(), String> {
    if password.chars().count() < 8 {
        return Err("a password needs at least 8 characters".into());
    }
    if password.contains(['\n', '\r', '\0']) {
        return Err("a password can't contain line breaks".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let h = hash("correct horse").unwrap();
        assert!(h.starts_with("$y$"));
        assert!(verify("correct horse", &h));
        assert!(!verify("wrong horse", &h));
        assert!(!verify("", "!"));
        assert!(check_new("short").is_err() && check_new("long enough").is_ok());
    }

    #[test]
    fn derive_is_repeatable() {
        let s = new_setting().unwrap();
        let a = derive("correct horse", &s).unwrap();
        assert_eq!(Some(a.clone()), derive("correct horse", &s));
        assert_ne!(Some(a.clone()), derive("wrong horse", &s));
        assert_ne!(Some(a), derive("correct horse", &new_setting().unwrap()));
    }
}
