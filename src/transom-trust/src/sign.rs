//! Test certificates and Authenticode signing, for the unit tests and the
//! VM tests' test disk (`transom-testsign`) only: a test root made on the
//! spot, never a real publisher's key, and never in the shipped trust
//! store (docs/security.md, "Testing").

use crate::authenticode::{CONTENT_TYPE, MESSAGE_DIGEST, RFC3161_TIMESTAMP, SIGNED_DATA, SPC_INDIRECT_DATA, TST_INFO};
use crate::der::{self, BIT_STRING, BOOLEAN, bits, ctx, explicit, int, null, octets, oid, seq, set, set_of, tlv, uint, utf8};
use crate::x509::{self, Hash};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

pub struct Key {
    pub pkcs8: Vec<u8>,
    pair: EcdsaKeyPair,
}

impl Key {
    pub fn generate() -> Key {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).expect("a test key").as_ref().to_vec();
        Key::from_pkcs8(&pkcs8)
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Key {
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &SystemRandom::new()).expect("a test key");
        Key { pkcs8: pkcs8.to_vec(), pair }
    }

    pub fn sign(&self, msg: &[u8]) -> Vec<u8> {
        self.pair.sign(&SystemRandom::new(), msg).expect("signing").as_ref().to_vec()
    }

    fn spki(&self) -> Vec<u8> {
        seq(&[&seq(&[&oid(x509::EC_PUBLIC_KEY), &oid(x509::P256)]), &bits(self.pair.public_key().as_ref())])
    }
}

fn ecdsa_alg() -> Vec<u8> {
    seq(&[&oid(x509::ECDSA_SHA256)])
}

fn sha256_alg() -> Vec<u8> {
    seq(&[&oid(Hash::Sha256.oid()), &null()])
}

pub fn name(cn: &str) -> Vec<u8> {
    seq(&[&set(&[&seq(&[&oid("2.5.4.3"), &utf8(cn)])])])
}

/// A test certificate and the key it certifies.
pub struct Issued {
    pub der: Vec<u8>,
    pub key: Key,
    pub name: Vec<u8>,
    pub serial: Vec<u8>,
}

/// Makes a certificate for `cn`, signed by `issuer` (itself when None),
/// valid from `from` to `to`; a CA, or for `eku`.
pub fn issue(cn: &str, issuer: Option<&Issued>, serial: u32, from: i64, to: i64, ca: bool, eku: Option<&str>) -> Issued {
    let key = Key::generate();
    let subject = name(cn);
    let issuer_name = issuer.map_or(subject.clone(), |i| i.name.clone());
    let mut exts = vec![seq(&[&oid("2.5.29.19"), &tlv(BOOLEAN, &[0xff]), &octets(&seq(&[&(if ca { tlv(BOOLEAN, &[0xff]) } else { Vec::new() })]))])];
    if let Some(u) = eku {
        exts.push(seq(&[&oid("2.5.29.37"), &octets(&seq(&[&oid(u)]))]));
    }
    let serial_b = serial.to_be_bytes().to_vec();
    let tbs = seq(&[
        &explicit(0, &int(2)),
        &uint(&serial_b),
        &ecdsa_alg(),
        &issuer_name,
        &seq(&[&crate::time::generalized(from), &crate::time::generalized(to)]),
        &subject,
        &key.spki(),
        &explicit(3, &seq(&exts.iter().map(Vec::as_slice).collect::<Vec<_>>())),
    ]);
    let sig = issuer.map_or_else(|| key.sign(&tbs), |i| i.key.sign(&tbs));
    let der = seq(&[&tbs, &ecdsa_alg(), &bits(&sig)]);
    Issued { der, key, name: subject, serial: der::uint_bytes(&serial_b).to_vec() }
}

fn attribute(o: &str, value: &[u8]) -> Vec<u8> {
    seq(&[&oid(o), &set(&[value])])
}

/// A SignerInfo over `content` (hashed into the message digest attribute)
/// with `content_type`, by `signer`, with optional unsigned attributes.
fn signer_info(signer: &Issued, issuer_name: &[u8], content: &[u8], content_type: &str, unsigned: Option<Vec<u8>>) -> (Vec<u8>, Vec<u8>) {
    let attrs = vec![attribute(CONTENT_TYPE, &oid(content_type)), attribute(MESSAGE_DIGEST, &octets(&Hash::Sha256.digest(content)))];
    let attr_set = set_of(&attrs);
    let sig = signer.key.sign(&attr_set);
    let mut implicit = attr_set.clone();
    implicit[0] = ctx(0);
    let mut parts = vec![int(1), seq(&[issuer_name, &uint(&signer.serial)]), sha256_alg(), implicit, ecdsa_alg(), octets(&sig)];
    if let Some(u) = unsigned {
        parts.push(tlv(ctx(1), &u));
    }
    (seq(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>()), sig)
}

fn signed_data(content_type: &str, content: &[u8], certs: &[&[u8]], signer_info: &[u8]) -> Vec<u8> {
    let sd = seq(&[&int(1), &set(&[&sha256_alg()]), &seq(&[&oid(content_type), &explicit(0, content)]), &tlv(ctx(0), &certs.concat()), &set(&[signer_info])]);
    seq(&[&oid(SIGNED_DATA), &explicit(0, &sd)])
}

/// An RFC 3161 time-stamp token for `signature`, at `when`.
fn timestamp_token(tsa: &Issued, tsa_issuer: &Issued, signature: &[u8], when: i64) -> Vec<u8> {
    let tst = seq(&[&int(1), &oid("1.2.3.4"), &seq(&[&sha256_alg(), &octets(&Hash::Sha256.digest(signature))]), &int(7), &crate::time::generalized(when)]);
    let (si, _) = signer_info(tsa, &tsa_issuer.name, &tst, TST_INFO, None);
    signed_data(TST_INFO, &octets(&tst), &[&tsa.der], &si)
}

/// What to sign with.
pub struct Signer<'a> {
    pub cert: &'a Issued,
    pub issuer: &'a Issued,
    /// Other certificates to include (intermediates).
    pub extra: Vec<&'a [u8]>,
    /// A time stamp: the TSA's certificate, its issuer, and the time.
    pub timestamp: Option<(&'a Issued, &'a Issued, i64)>,
}

/// Signs a PE file's bytes (any old signature is dropped first). The file
/// is padded to 8 bytes, as signtool does.
pub fn sign_pe(data: &[u8], s: &Signer) -> Result<Vec<u8>, String> {
    let head = &data[..data.len().min(64 * 1024)];
    let l = crate::pe::layout(head, data.len() as u64)?;
    let mut out = match l.table {
        Some((at, _)) => data[..at as usize].to_vec(),
        None => data.to_vec(),
    };
    out[l.cert_dir as usize..l.cert_dir as usize + 8].fill(0);
    while out.len() % 8 != 0 {
        out.push(0);
    }
    let plain = crate::pe::Layout { table: None, len: out.len() as u64, ..l.clone() };
    let hash = crate::pe::hash(&mut std::io::Cursor::new(&out), &plain, Hash::Sha256).map_err(|e| e.to_string())?;
    let spc = seq(&[&seq(&[&oid("1.3.6.1.4.1.311.2.1.15"), &seq(&[&tlv(BIT_STRING, &[0])])]), &seq(&[&sha256_alg(), &octets(&hash)])]);
    // Signed over the content's value (without its own tag and length).
    let spc_value = der::parse(&spc).map_err(|e| e.0)?.value.to_vec();
    let (si, sig) = signer_info(s.cert, &s.issuer.name, &spc_value, SPC_INDIRECT_DATA, None);
    // A time stamp over this signature, as an unsigned attribute.
    let si = match s.timestamp {
        Some((tsa, tsa_issuer, when)) => {
            let tok = attribute(RFC3161_TIMESTAMP, &timestamp_token(tsa, tsa_issuer, &sig, when));
            let mut parts = der::parse(&si).map_err(|e| e.0)?.children().map_err(|e| e.0)?.iter().map(|t| t.raw.to_vec()).collect::<Vec<_>>();
            parts.push(tlv(ctx(1), &tok));
            seq(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>())
        }
        None => si,
    };
    let mut certs: Vec<&[u8]> = vec![&s.cert.der];
    certs.extend(s.extra.iter().copied());
    let blob = signed_data(SPC_INDIRECT_DATA, &spc, &certs, &si);
    let mut entry_len = 8 + blob.len();
    entry_len = entry_len.div_ceil(8) * 8;
    let at = out.len() as u32;
    let mut entry = Vec::with_capacity(entry_len);
    entry.extend_from_slice(&(entry_len as u32).to_le_bytes());
    entry.extend_from_slice(&0x0200u16.to_le_bytes());
    entry.extend_from_slice(&2u16.to_le_bytes());
    entry.extend_from_slice(&blob);
    entry.resize(entry_len, 0);
    out.extend_from_slice(&entry);
    let d = l.cert_dir as usize;
    out[d..d + 4].copy_from_slice(&at.to_le_bytes());
    out[d + 4..d + 8].copy_from_slice(&(entry_len as u32).to_le_bytes());
    Ok(out)
}

/// A tiny but well-formed PE32+ program (headers and one section), for
/// the unit tests.
pub fn tiny_pe() -> Vec<u8> {
    let mut b = vec![0u8; 0x400];
    b[0..2].copy_from_slice(b"MZ");
    b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    let coff = 0x84;
    b[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes());
    b[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes());
    b[coff + 16..coff + 18].copy_from_slice(&240u16.to_le_bytes());
    let opt = coff + 20;
    b[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    b[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
    let sect = opt + 240;
    b[sect..sect + 5].copy_from_slice(b".text");
    b[sect + 16..sect + 20].copy_from_slice(&0x200u32.to_le_bytes());
    b[sect + 20..sect + 24].copy_from_slice(&0x200u32.to_le_bytes());
    for (i, x) in b[0x200..0x400].iter_mut().enumerate() {
        *x = (i * 7) as u8;
    }
    b
}
