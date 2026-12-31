//! `transom admin secureboot enroll` (docs/updates.md): asks shim's
//! MokManager to enroll Transom's certificates at the next start (for a PC
//! whose Secure Boot will be switched on, or one with a newer key).

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use transom_config::secureboot::{self, EFIVARS, ENROLL_PASSWORD, SHIM};

pub fn describe() -> String {
    "ask MokManager to enroll Transom's Secure Boot keys at the next start".into()
}

fn write_var(name: &str, data: &[u8]) -> Result<(), String> {
    let path = format!("{EFIVARS}/{name}-{SHIM}");
    let mut b = 7u32.to_le_bytes().to_vec();
    b.extend_from_slice(data);
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(&b).map_err(|e| format!("writing the firmware's {name}: {e}"))
}

pub fn enroll() -> Result<String, String> {
    if secureboot::state() == secureboot::State::Bios {
        return Err("this PC started the BIOS way: it has no Secure Boot (start it the UEFI way)".into());
    }
    let have = secureboot::enrolled();
    let certs: Vec<(String, Vec<u8>)> = secureboot::certificates().into_iter().filter(|(n, _)| !have.contains(n)).collect();
    if certs.is_empty() {
        return Ok("Transom's keys are enrolled already.".into());
    }
    let list = secureboot::mok_new(&certs.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>());
    // MokAuth: SHA-256 of the list and the password (UCS-2), which
    // MokManager checks what is typed against.
    let mut h = Sha256::new();
    h.update(&list);
    h.update(ENROLL_PASSWORD.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>());
    write_var("MokNew", &list)?;
    write_var("MokAuth", &h.finalize())?;
    Ok(format!(
        "At the next start a blue MokManager screen asks to enroll {} key{}: press a key, choose Enroll MOK, Continue, Yes, type the password {ENROLL_PASSWORD}, then Reboot.",
        certs.len(),
        if certs.len() == 1 { "" } else { "s" }
    ))
}
