//! transom-testsign: Authenticode signatures for the VM tests of the
//! first-run check (docs/security.md, Testing), made with a test root
//! created on the spot, never a real publisher's key.
//!
//!   transom-testsign DIR IN.exe OUT.exe [IN.exe OUT.exe ...]
//!
//! Makes a test PKI (a root, a code-signing CA, a publisher "Transom Test
//! Publisher", a time-stamping root and service) and signs each program
//! with a time stamp. DIR gets root.pem and fingerprint.txt (the root's
//! SHA-256, for [security] trusted_publishers = sha256:...). The root is
//! included in each signature (a pinned certificate must be in it).

use transom_trust::sign::{Signer, issue, sign_pe};
use transom_trust::x509::{Cert, EKU_CODE_SIGNING, EKU_TIME_STAMPING};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 || args.len() % 2 == 0 {
        eprintln!("usage: transom-testsign DIR IN.exe OUT.exe [IN.exe OUT.exe ...]");
        std::process::exit(2);
    }
    let dir = std::path::Path::new(&args[0]);
    std::fs::create_dir_all(dir).expect("the folder");
    let now = transom_trust::time::now();
    let day = 86400;
    let root = issue("Transom Test Root (tests only)", None, 1, now - 400 * day, now + 3650 * day, true, None);
    let ca = issue("Transom Test Code Signing CA", Some(&root), 2, now - 300 * day, now + 1000 * day, true, None);
    let leaf = issue("Transom Test Publisher", Some(&ca), 3, now - 200 * day, now + 300 * day, false, Some(EKU_CODE_SIGNING));
    let tsa = issue("Transom Test Time Stamping", Some(&root), 4, now - 300 * day, now + 1000 * day, false, Some(EKU_TIME_STAMPING));
    let rc = Cert::parse(&root.der).expect("the root");
    std::fs::write(dir.join("root.pem"), transom_trust::store::to_pem(&rc)).expect("root.pem");
    std::fs::write(dir.join("fingerprint.txt"), format!("{}\n", rc.fingerprint())).expect("fingerprint.txt");
    let signer = Signer { cert: &leaf, issuer: &ca, extra: vec![&ca.der, &root.der], timestamp: Some((&tsa, &root, now - 60)) };
    for pair in args[1..].chunks(2) {
        let data = std::fs::read(&pair[0]).unwrap_or_else(|e| panic!("{}: {e}", pair[0]));
        let signed = sign_pe(&data, &signer).unwrap_or_else(|e| panic!("{}: {e}", pair[0]));
        std::fs::write(&pair[1], signed).unwrap_or_else(|e| panic!("{}: {e}", pair[1]));
        println!("signed {} -> {}", pair[0], pair[1]);
    }
}
