//! Signatures made with test certificates here, then checked.

use crate::authenticode::{Signature, check};
use crate::sign::{Signer, issue, sign_pe, tiny_pe};
use crate::store::{Anchor, Store};
use crate::x509::{Cert, EKU_CODE_SIGNING, EKU_TIME_STAMPING};
use crate::{Check, Mode, Policy};
use std::io::Cursor;

const DAY: i64 = 86400;
const NOW: i64 = 1_796_428_800; // 2026-12-05

struct Pki {
    root: crate::sign::Issued,
    inter: crate::sign::Issued,
    leaf: crate::sign::Issued,
    tsa_root: crate::sign::Issued,
    tsa: crate::sign::Issued,
}

fn pki(leaf_from: i64, leaf_to: i64) -> Pki {
    let root = issue("Transom Test Root", None, 1, NOW - 3650 * DAY, NOW + 3650 * DAY, true, None);
    let inter = issue("Transom Test Code Signing CA", Some(&root), 2, NOW - 1000 * DAY, NOW + 1000 * DAY, true, None);
    let leaf = issue("Test Publisher Pty Ltd", Some(&inter), 3, leaf_from, leaf_to, false, Some(EKU_CODE_SIGNING));
    let tsa_root = issue("Transom Test Time Root", None, 4, NOW - 3650 * DAY, NOW + 3650 * DAY, true, None);
    let tsa = issue("Transom Test TSA", Some(&tsa_root), 5, NOW - 1000 * DAY, NOW + 1000 * DAY, false, Some(EKU_TIME_STAMPING));
    Pki { root, inter, leaf, tsa_root, tsa }
}

fn store(p: &Pki) -> Store {
    Store { code_roots: vec![Cert::parse(&p.root.der).unwrap()], time_roots: vec![Cert::parse(&p.tsa_root.der).unwrap()], pinned: Vec::new() }
}

fn signed(p: &Pki, ts: Option<i64>) -> Vec<u8> {
    let s = Signer { cert: &p.leaf, issuer: &p.inter, extra: vec![&p.inter.der], timestamp: ts.map(|t| (&p.tsa, &p.tsa_root, t)) };
    sign_pe(&tiny_pe(), &s).unwrap()
}

fn verify(data: &[u8], st: &Store, now: i64) -> Signature {
    check(&mut Cursor::new(data), data.len() as u64, st, now)
}

#[test]
fn unsigned_program() {
    let p = pki(NOW - 10 * DAY, NOW + 300 * DAY);
    assert_eq!(verify(&tiny_pe(), &store(&p), NOW), Signature::Unsigned);
}

#[test]
fn valid_signature() {
    let p = pki(NOW - 10 * DAY, NOW + 300 * DAY);
    match verify(&signed(&p, None), &store(&p), NOW) {
        Signature::Valid(s) => {
            assert_eq!(s.publisher, "Test Publisher Pty Ltd");
            assert_eq!(s.issuer, "Transom Test Code Signing CA");
            assert_eq!(s.anchor, Anchor::Root("Transom Test Root".into()));
            assert_eq!(s.chain.len(), 3);
            assert_eq!(s.timestamp, None);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn changed_after_signing() {
    let p = pki(NOW - 10 * DAY, NOW + 300 * DAY);
    let mut d = signed(&p, None);
    d[0x300] ^= 1;
    assert!(matches!(verify(&d, &store(&p), NOW), Signature::Invalid(e) if e.contains("changed since it was signed")));
    // Data slipped in after the signature.
    let mut d = signed(&p, None);
    d.extend_from_slice(b"extra");
    assert!(matches!(verify(&d, &store(&p), NOW), Signature::Invalid(e) if e.contains("after its signature")));
}

#[test]
fn untrusted_root() {
    let p = pki(NOW - 10 * DAY, NOW + 300 * DAY);
    let other = pki(NOW - 10 * DAY, NOW + 300 * DAY);
    assert!(matches!(verify(&signed(&p, None), &store(&other), NOW), Signature::Invalid(e) if e.contains("doesn't lead to a certificate")));
    // An administrator's listed fingerprint (of the intermediate) makes it count.
    let mut st = store(&other);
    st.pinned = vec![Cert::parse(&p.inter.der).unwrap().fingerprint()];
    assert!(matches!(verify(&signed(&p, None), &st, NOW), Signature::Valid(s) if matches!(s.anchor, Anchor::Pinned(_))));
}

#[test]
fn expired_certificate_needs_a_timestamp() {
    // Signed while the certificate was valid (60 days ago), checked now.
    let p = pki(NOW - 100 * DAY, NOW - 30 * DAY);
    assert!(matches!(verify(&signed(&p, None), &store(&p), NOW), Signature::Invalid(e) if e.contains("wasn't valid then")));
    match verify(&signed(&p, Some(NOW - 60 * DAY)), &store(&p), NOW) {
        Signature::Valid(s) => assert_eq!(s.timestamp, Some(NOW - 60 * DAY)),
        other => panic!("{other:?}"),
    }
    // A time stamp from a time-stamping root this computer doesn't trust
    // doesn't count.
    let mut st = store(&p);
    st.time_roots.clear();
    assert!(matches!(verify(&signed(&p, Some(NOW - 60 * DAY)), &st, NOW), Signature::Invalid(_)));
}

#[test]
fn wrong_usage() {
    let root = issue("R", None, 1, NOW - DAY, NOW + DAY, true, None);
    let leaf = issue("Web server", Some(&root), 2, NOW - DAY, NOW + DAY, false, Some("1.3.6.1.5.5.7.3.1"));
    let d = sign_pe(&tiny_pe(), &Signer { cert: &leaf, issuer: &root, extra: vec![], timestamp: None }).unwrap();
    let st = Store { code_roots: vec![Cert::parse(&root.der).unwrap()], ..Default::default() };
    assert!(matches!(verify(&d, &st, NOW), Signature::Invalid(e) if e.contains("isn't for signing programs")));
}

#[test]
fn policy() {
    let p = pki(NOW - 10 * DAY, NOW + 300 * DAY);
    let sig = verify(&signed(&p, None), &store(&p), NOW);
    let c = |sig: Signature, bad: bool, allowed: bool| Check { sha256: [0; 32], known_bad: bad, allowed, signature: sig };
    let open = Policy::default();
    assert_eq!(open.mode(&c(sig.clone(), false, false)), Mode::Normal);
    assert_eq!(open.mode(&c(Signature::Unsigned, false, false)), Mode::Trial);
    assert_eq!(open.mode(&c(Signature::Invalid("x".into()), false, false)), Mode::Trial);
    assert_eq!(open.mode(&c(sig.clone(), true, false)), Mode::Refused);
    assert_eq!(open.mode(&c(Signature::Unsigned, true, true)), Mode::Trial);
    let listed = Policy { listed_only: true, publishers: vec!["test publisher pty ltd".into()] };
    assert_eq!(listed.mode(&c(sig.clone(), false, false)), Mode::Normal);
    let other = Policy { listed_only: true, publishers: vec!["Someone Else".into()] };
    assert_eq!(other.mode(&c(sig, false, false)), Mode::Trial);
}

/// Real signed programs, when given (not in the repository):
/// TRANSOM_TRUST_SAMPLES=dir-of-signed-exes TRANSOM_TRUST_ROOTS=dir cargo test -- --nocapture real
#[test]
fn real_programs() {
    let (Ok(dir), Ok(roots)) = (std::env::var("TRANSOM_TRUST_SAMPLES"), std::env::var("TRANSOM_TRUST_ROOTS")) else { return };
    let st = Store::load(std::path::Path::new(&roots), &[]);
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let r = crate::authenticode::check_file(&e.path(), &st, crate::time::now());
        println!("{}: {r:?}", e.path().display());
    }
}
