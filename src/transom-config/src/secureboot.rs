//! Secure Boot (docs/updates.md): whether the firmware checks what starts,
//! and whether Transom's keys are among the Machine Owner Keys shim trusts.

use std::fs;
use std::path::Path;

pub const EFIVARS: &str = "/sys/firmware/efi/efivars";
/// UEFI's own variables (SecureBoot, BootOrder ...).
pub const EFI_GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
/// shim's variables (MokListRT, MokNew ...).
pub const SHIM: &str = "605dab50-e046-4300-abb6-3dd810dd8b23";
/// The firmware's own trusted keys (db).
pub const IMAGE_SECURITY: &str = "d719b2cb-3d3a-4596-a3bc-dad00e67656f";
/// Transom's Secure Boot certificates (DER).
pub const CERTS: &str = "/usr/lib/transom/secureboot";
/// What `transom admin secureboot enroll` asks MokManager to confirm with.
pub const ENROLL_PASSWORD: &str = "transom";

/// A variable's value, without its four bytes of attributes.
pub fn read_var(name: &str, guid: &str) -> Option<Vec<u8>> {
    fs::read(format!("{EFIVARS}/{name}-{guid}")).ok().map(|b| b.get(4..).unwrap_or(&[]).to_vec())
}

/// Transom's certificates: (name, DER bytes), the development key first.
pub fn certificates() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = fs::read_dir(CERTS)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".cer"))
        .filter_map(|e| Some((e.file_name().to_string_lossy().trim_end_matches(".cer").to_string(), fs::read(e.path()).ok()?)))
        .collect();
    v.sort_by_key(|(n, _)| (n.contains("spare"), n.clone()));
    v
}

#[derive(Debug, PartialEq)]
pub enum State {
    /// Started the BIOS way (no UEFI).
    Bios,
    Off,
    On,
}

pub fn state() -> State {
    if !Path::new("/sys/firmware/efi").exists() {
        return State::Bios;
    }
    match read_var("SecureBoot", EFI_GLOBAL) {
        Some(v) if v.first() == Some(&1) => State::On,
        _ => State::Off,
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Which of Transom's certificates shim (MokListRT) or the firmware (db) trusts.
pub fn enrolled() -> Vec<String> {
    let mok = read_var("MokListRT", SHIM).unwrap_or_default();
    let db = read_var("db", IMAGE_SECURITY).unwrap_or_default();
    certificates().into_iter().filter(|(_, der)| contains(&mok, der) || contains(&db, der)).map(|(n, _)| n).collect()
}

/// Whether an enrolment waits for MokManager at the next start.
pub fn pending() -> bool {
    Path::new(&format!("{EFIVARS}/MokNew-{SHIM}")).exists()
}

/// GUID text to its bytes as UEFI stores them (first three fields little-endian).
pub fn guid_bytes(g: &str) -> Option<[u8; 16]> {
    let hex: String = g.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let b: Vec<u8> = (0..16).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)).collect::<Result<_, _>>().ok()?;
    let mut o = [0u8; 16];
    o[..4].copy_from_slice(&[b[3], b[2], b[1], b[0]]);
    o[4..6].copy_from_slice(&[b[5], b[4]]);
    o[6..8].copy_from_slice(&[b[7], b[6]]);
    o[8..].copy_from_slice(&b[8..]);
    Some(o)
}

/// MokNew's value: one EFI_SIGNATURE_LIST (X.509, owner shim) per certificate.
pub fn mok_new(certs: &[Vec<u8>]) -> Vec<u8> {
    let x509 = guid_bytes("a5c059a1-94e4-4aa7-87b5-ab155c2bf072").unwrap();
    let owner = guid_bytes(SHIM).unwrap();
    let mut v = Vec::new();
    for c in certs {
        let size = 16 + c.len() as u32;
        v.extend_from_slice(&x509);
        v.extend_from_slice(&(28 + size).to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(&size.to_le_bytes());
        v.extend_from_slice(&owner);
        v.extend_from_slice(c);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_list() {
        let l = mok_new(&[vec![1, 2, 3]]);
        assert_eq!(l.len(), 28 + 16 + 3);
        assert_eq!(&l[..4], &[0xa1, 0x59, 0xc0, 0xa5]);
        assert_eq!(u32::from_le_bytes(l[16..20].try_into().unwrap()), 47);
        assert_eq!(u32::from_le_bytes(l[24..28].try_into().unwrap()), 19);
        assert_eq!(&l[44..], &[1, 2, 3]);
    }
}
