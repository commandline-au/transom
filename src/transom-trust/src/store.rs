//! The certificates a signature must lead to: the roots Microsoft's
//! Trusted Root Program trusts for code signing and for time stamping
//! (docs/security.md, "The trust store"), shipped in the read-only system,
//! and the certificates an administrator names in `[security]
//! trusted_publishers` (`sha256:FINGERPRINT`).

use crate::x509::Cert;
use std::path::Path;

/// The shipped roots: `code-signing.pem` and `time-stamping.pem`.
pub const DIR: &str = "/usr/lib/transom/codesign";

#[derive(Debug, Clone, Default)]
pub struct Store {
    pub code_roots: Vec<Cert>,
    pub time_roots: Vec<Cert>,
    /// SHA-256 fingerprints (upper-case hex) of certificates an
    /// administrator trusts: a publisher's own, or a CA of theirs.
    pub pinned: Vec<String>,
}

/// The certificates in a PEM file (others in it are skipped).
pub fn pem_certs(text: &str) -> Vec<Cert> {
    let mut out = Vec::new();
    let mut body: Option<String> = None;
    for line in text.lines() {
        let l = line.trim();
        if l == "-----BEGIN CERTIFICATE-----" {
            body = Some(String::new());
        } else if l == "-----END CERTIFICATE-----" {
            if let Some(b) = body.take().and_then(|b| base64(&b)) {
                if let Ok(c) = Cert::parse(&b) {
                    out.push(c);
                }
            }
        } else if let Some(b) = body.as_mut() {
            b.push_str(l);
        }
    }
    out
}

/// Standard base64 (padding optional, whitespace ignored).
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut n) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        n += 1;
        if n == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0;
            n = 0;
        }
    }
    match n {
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        0 => {}
        _ => return None,
    }
    Some(out)
}

pub fn base64_encode(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(A[(n >> 18) as usize & 63] as char);
        s.push(A[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    s
}

pub fn to_pem(c: &Cert) -> String {
    let b = base64_encode(&c.raw);
    let mut s = String::from("-----BEGIN CERTIFICATE-----\n");
    for chunk in b.as_bytes().chunks(64) {
        s.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        s.push('\n');
    }
    s.push_str("-----END CERTIFICATE-----\n");
    s
}

impl Store {
    /// The shipped roots in `dir`, with `pinned` fingerprints (from
    /// `[security] trusted_publishers`).
    pub fn load(dir: &Path, pinned: &[String]) -> Store {
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).map(|t| pem_certs(&t)).unwrap_or_default();
        Store { code_roots: read("code-signing.pem"), time_roots: read("time-stamping.pem"), pinned: pinned.iter().map(|p| normalise_fingerprint(p)).collect() }
    }

    pub fn system(pinned: &[String]) -> Store {
        Store::load(Path::new(DIR), pinned)
    }
}

/// `sha256:ab:cd...`, `AB CD ...` or plain hex, as upper-case hex.
pub fn normalise_fingerprint(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("sha256:").or_else(|| s.strip_prefix("SHA256:")).unwrap_or(s);
    s.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase()
}

/// How a chain ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Anchor {
    /// At a root in the shipped store (its name).
    Root(String),
    /// At a certificate an administrator listed (its fingerprint).
    Pinned(String),
}

/// What a chain is checked for.
pub struct Want<'a> {
    pub usage: &'a str,
    pub at: i64,
}

/// Finds a path from `leaf` through `pool` (the signature's own
/// certificates) to one of `roots` or a pinned certificate, every
/// certificate valid at `want.at`, each issuer a CA (where it says) allowed
/// `want.usage`, and each signature checking out. Returns how it ended and
/// the certificates on the way (the leaf first).
pub fn chain(leaf: &Cert, pool: &[Cert], roots: &[Cert], pinned: &[String], want: &Want) -> Result<(Anchor, Vec<Cert>), String> {
    if !leaf.valid_at(want.at) {
        return Err(format!(
            "the publisher's certificate wasn't valid then (valid {} to {}, signed {})",
            crate::time::show(leaf.not_before),
            crate::time::show(leaf.not_after),
            crate::time::show(want.at)
        ));
    }
    if !leaf.allows(want.usage) {
        return Err("the publisher's certificate isn't for signing programs".into());
    }
    let mut path = vec![leaf.clone()];
    match walk(leaf, pool, roots, pinned, want, &mut path, 0) {
        Some(a) => Ok((a, path)),
        None => Err(if roots.is_empty() && pinned.is_empty() {
            "no trusted certificates are installed (the trust store is missing)".into()
        } else {
            format!("it doesn't lead to a certificate this computer trusts (issued by {})", path.last().map(|c| c.issuer_name()).unwrap_or_default())
        }),
    }
}

fn walk(cur: &Cert, pool: &[Cert], roots: &[Cert], pinned: &[String], want: &Want, path: &mut Vec<Cert>, depth: usize) -> Option<Anchor> {
    let fp = cur.fingerprint();
    if pinned.contains(&fp) {
        return Some(Anchor::Pinned(fp));
    }
    if roots.iter().any(|r| r.raw == cur.raw) {
        return Some(Anchor::Root(cur.name()));
    }
    for r in roots {
        if r.subject == cur.issuer && r.valid_at(want.at) && cur.signed_by(r) {
            path.push(r.clone());
            return Some(Anchor::Root(r.name()));
        }
    }
    if depth >= 8 {
        return None;
    }
    for c in pool {
        if c.raw == cur.raw || c.subject != cur.issuer || c.ca == Some(false) || !c.valid_at(want.at) || !c.allows(want.usage) || path.iter().any(|p| p.raw == c.raw) {
            continue;
        }
        if !cur.signed_by(c) {
            continue;
        }
        path.push(c.clone());
        if let Some(a) = walk(c, pool, roots, pinned, want, path, depth + 1) {
            return Some(a);
        }
        path.pop();
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_round_trip() {
        for s in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0xff, 0, 0x80, 7, 9]] {
            assert_eq!(super::base64(&super::base64_encode(s)).unwrap(), s);
        }
        assert_eq!(super::normalise_fingerprint("sha256:ab:CD 01"), "ABCD01");
    }
}
