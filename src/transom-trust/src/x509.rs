//! Certificates (X.509) and the signatures in them and in Authenticode,
//! checked with ring: RSA (PKCS #1 v1.5) and ECDSA on P-256 and P-384,
//! with SHA-1 (old signatures), SHA-256, SHA-384 and SHA-512.

use crate::der::{self, BIT_STRING, Error, INTEGER, OCTET_STRING, Result, SEQUENCE, Tlv};
use ring::signature;

pub const RSA: &str = "1.2.840.113549.1.1.1";
pub const RSA_PSS: &str = "1.2.840.113549.1.1.10";
pub const EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
pub const P256: &str = "1.2.840.10045.3.1.7";
pub const P384: &str = "1.3.132.0.34";
pub const ECDSA_SHA256: &str = "1.2.840.10045.4.3.2";
pub const ECDSA_SHA384: &str = "1.2.840.10045.4.3.3";
pub const SHA256_RSA: &str = "1.2.840.113549.1.1.11";

pub const EKU_CODE_SIGNING: &str = "1.3.6.1.5.5.7.3.3";
pub const EKU_TIME_STAMPING: &str = "1.3.6.1.5.5.7.3.8";
pub const EKU_ANY: &str = "2.5.29.37.0";
/// Microsoft's "lifetime signing": the signature lasts only as long as the
/// certificate, timestamp or not.
pub const EKU_LIFETIME_SIGNING: &str = "1.3.6.1.4.1.311.10.3.13";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    pub fn from_oid(oid: &str) -> Option<Hash> {
        match oid {
            "1.3.14.3.2.26" => Some(Hash::Sha1),
            "2.16.840.1.101.3.4.2.1" => Some(Hash::Sha256),
            "2.16.840.1.101.3.4.2.2" => Some(Hash::Sha384),
            "2.16.840.1.101.3.4.2.3" => Some(Hash::Sha512),
            _ => None,
        }
    }

    pub fn oid(self) -> &'static str {
        match self {
            Hash::Sha1 => "1.3.14.3.2.26",
            Hash::Sha256 => "2.16.840.1.101.3.4.2.1",
            Hash::Sha384 => "2.16.840.1.101.3.4.2.2",
            Hash::Sha512 => "2.16.840.1.101.3.4.2.3",
        }
    }

    pub fn algorithm(self) -> &'static ring::digest::Algorithm {
        match self {
            Hash::Sha1 => &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
            Hash::Sha256 => &ring::digest::SHA256,
            Hash::Sha384 => &ring::digest::SHA384,
            Hash::Sha512 => &ring::digest::SHA512,
        }
    }

    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        ring::digest::digest(self.algorithm(), data).as_ref().to_vec()
    }

    pub fn name(self) -> &'static str {
        match self {
            Hash::Sha1 => "SHA-1",
            Hash::Sha256 => "SHA-256",
            Hash::Sha384 => "SHA-384",
            Hash::Sha512 => "SHA-512",
        }
    }
}

/// An AlgorithmIdentifier's OID (its parameters aren't needed here, PSS's
/// aside, which isn't supported).
pub fn alg_oid(t: &Tlv) -> Result<String> {
    t.expect(SEQUENCE, "an algorithm")?.reader().next()?.oid()
}

/// What a signature algorithm says about the hash, for a certificate's
/// own signature (`sha256WithRSAEncryption`, `ecdsa-with-SHA384`) or a
/// signer's (`rsaEncryption` with a separate digest algorithm).
pub fn sig_hash(sig_alg: &str, digest_alg: Option<Hash>) -> Result<Hash> {
    let h = match sig_alg {
        "1.2.840.113549.1.1.5" | "1.3.14.3.2.29" => Some(Hash::Sha1),
        "1.2.840.113549.1.1.11" => Some(Hash::Sha256),
        "1.2.840.113549.1.1.12" => Some(Hash::Sha384),
        "1.2.840.113549.1.1.13" => Some(Hash::Sha512),
        "1.2.840.10045.4.3.2" => Some(Hash::Sha256),
        "1.2.840.10045.4.3.3" => Some(Hash::Sha384),
        "1.2.840.10045.4.3.4" => Some(Hash::Sha512),
        "1.2.840.10045.4.1" => Some(Hash::Sha1),
        RSA | EC_PUBLIC_KEY => digest_alg,
        RSA_PSS => return der::err("RSA-PSS signatures aren't supported"),
        _ => return Err(Error(format!("signature algorithm {sig_alg} isn't supported"))),
    };
    h.ok_or_else(|| Error("a signature names no hash".into()))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    /// The RSAPublicKey (PKCS #1) and the modulus's size in bits.
    Rsa { der: Vec<u8>, bits: usize },
    /// An uncompressed point on P-256 or P-384.
    Ec { curve: &'static str, point: Vec<u8> },
}

impl Key {
    /// From a SubjectPublicKeyInfo.
    pub fn from_spki(t: &Tlv) -> Result<Key> {
        let mut r = t.expect(SEQUENCE, "a public key")?.reader();
        let alg = r.expect(SEQUENCE, "a key's algorithm")?;
        let mut ar = alg.reader();
        let oid = ar.next()?.oid()?;
        let bits = r.expect(BIT_STRING, "a key")?;
        let key = bits.value.get(1..).ok_or_else(|| Error("an empty key".into()))?;
        match oid.as_str() {
            RSA => {
                let k = der::parse(key)?;
                let n = k.reader().expect(INTEGER, "a modulus")?;
                let bits = der::uint_bytes(n.value).len() * 8;
                Ok(Key::Rsa { der: key.to_vec(), bits })
            }
            EC_PUBLIC_KEY => {
                let curve = match ar.next()?.oid()?.as_str() {
                    P256 => P256,
                    P384 => P384,
                    c => return Err(Error(format!("elliptic curve {c} isn't supported"))),
                };
                Ok(Key::Ec { curve, point: key.to_vec() })
            }
            _ => Err(Error(format!("key type {oid} isn't supported"))),
        }
    }

    /// Checks `sig` over `msg`, hashed with `hash`.
    pub fn verify(&self, hash: Hash, msg: &[u8], sig: &[u8]) -> Result<()> {
        use signature::*;
        let alg: &'static dyn VerificationAlgorithm = match (self, hash) {
            (Key::Rsa { bits, .. }, h) if *bits >= 2048 => match h {
                Hash::Sha1 => &RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY,
                Hash::Sha256 => &RSA_PKCS1_2048_8192_SHA256,
                Hash::Sha384 => &RSA_PKCS1_2048_8192_SHA384,
                Hash::Sha512 => &RSA_PKCS1_2048_8192_SHA512,
            },
            (Key::Rsa { .. }, Hash::Sha1) => &RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
            (Key::Rsa { .. }, Hash::Sha256) => &RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
            (Key::Rsa { .. }, Hash::Sha512) => &RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
            (Key::Ec { curve: P256, .. }, Hash::Sha256) => &ECDSA_P256_SHA256_ASN1,
            (Key::Ec { curve: P256, .. }, Hash::Sha384) => &ECDSA_P256_SHA384_ASN1,
            (Key::Ec { curve: P384, .. }, Hash::Sha256) => &ECDSA_P384_SHA256_ASN1,
            (Key::Ec { curve: P384, .. }, Hash::Sha384) => &ECDSA_P384_SHA384_ASN1,
            _ => return Err(Error(format!("{} with this key isn't supported", hash.name()))),
        };
        let key = match self {
            Key::Rsa { der, .. } => der.as_slice(),
            Key::Ec { point, .. } => point.as_slice(),
        };
        UnparsedPublicKey::new(alg, key).verify(msg, sig).map_err(|_| Error("the signature doesn't match".into()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cert {
    pub raw: Vec<u8>,
    tbs: Vec<u8>,
    sig_alg: String,
    sig: Vec<u8>,
    pub serial: Vec<u8>,
    /// The issuer's and subject's names as encoded (compared byte for byte).
    pub issuer: Vec<u8>,
    pub subject: Vec<u8>,
    pub not_before: i64,
    pub not_after: i64,
    pub key: Key,
    /// basicConstraints' cA, if the extension is there.
    pub ca: Option<bool>,
    /// Extended key usages, if the extension is there.
    pub eku: Option<Vec<String>>,
    pub subject_key_id: Option<Vec<u8>>,
}

impl Cert {
    pub fn parse(raw: &[u8]) -> Result<Cert> {
        let top = der::parse(raw)?.expect(SEQUENCE, "a certificate")?;
        let mut r = top.reader();
        let tbs = r.expect(SEQUENCE, "a certificate's body")?;
        let sig_alg = alg_oid(&r.next()?)?;
        let sig = r.expect(BIT_STRING, "a certificate's signature")?;
        let mut t = tbs.reader();
        t.optional(der::ctx(0))?;
        let serial = t.expect(INTEGER, "a serial number")?;
        t.expect(SEQUENCE, "the signature algorithm")?;
        let issuer = t.expect(SEQUENCE, "the issuer")?;
        let validity = t.expect(SEQUENCE, "the validity")?;
        let subject = t.expect(SEQUENCE, "the subject")?;
        let spki = t.next()?;
        let mut v = validity.reader();
        let not_before = crate::time::parse(&v.next()?)?;
        let not_after = crate::time::parse(&v.next()?)?;
        let key = Key::from_spki(&spki)?;
        let (mut ca, mut eku, mut ski) = (None, None, None);
        while !t.is_empty() {
            let x = t.next()?;
            if x.tag != der::ctx(3) {
                continue;
            }
            for ext in der::parse(x.value)?.expect(SEQUENCE, "extensions")?.children()? {
                let mut e = ext.expect(SEQUENCE, "an extension")?.reader();
                let id = e.next()?.oid()?;
                e.optional(der::BOOLEAN)?;
                let val = e.expect(OCTET_STRING, "an extension's value")?;
                match id.as_str() {
                    "2.5.29.19" => {
                        let bc = der::parse(val.value)?;
                        let mut b = bc.reader();
                        ca = Some(b.optional(der::BOOLEAN)?.is_some_and(|x| x.value.first().is_some_and(|&v| v != 0)));
                    }
                    "2.5.29.37" => {
                        let list = der::parse(val.value)?.children()?;
                        eku = Some(list.iter().map(|o| o.oid()).collect::<Result<Vec<_>>>()?);
                    }
                    "2.5.29.14" => ski = Some(der::parse(val.value)?.expect(OCTET_STRING, "a key id")?.value.to_vec()),
                    _ => {}
                }
            }
        }
        Ok(Cert {
            raw: raw.to_vec(),
            tbs: tbs.raw.to_vec(),
            sig_alg,
            sig: sig.value.get(1..).unwrap_or_default().to_vec(),
            serial: der::uint_bytes(serial.value).to_vec(),
            issuer: issuer.raw.to_vec(),
            subject: subject.raw.to_vec(),
            not_before,
            not_after,
            key,
            ca,
            eku,
            subject_key_id: ski,
        })
    }

    /// Whether `issuer`'s key signed this certificate.
    pub fn signed_by(&self, issuer: &Cert) -> bool {
        let Ok(h) = sig_hash(&self.sig_alg, None) else { return false };
        issuer.key.verify(h, &self.tbs, &self.sig).is_ok()
    }

    pub fn valid_at(&self, t: i64) -> bool {
        self.not_before <= t && t <= self.not_after
    }

    /// Whether it may sign for `usage` (an extended key usage): yes if it
    /// lists it or any usage, or names none at all.
    pub fn allows(&self, usage: &str) -> bool {
        self.eku.as_ref().is_none_or(|e| e.iter().any(|u| u == usage || u == EKU_ANY))
    }

    pub fn self_issued(&self) -> bool {
        self.issuer == self.subject
    }

    /// SHA-256 of the whole certificate, in upper-case hex (its
    /// fingerprint, as Windows and browsers show it).
    pub fn fingerprint(&self) -> String {
        hex_upper(&Hash::Sha256.digest(&self.raw))
    }

    /// The subject's common name, or its organisation.
    pub fn name(&self) -> String {
        name_field(&self.subject, "2.5.4.3").or_else(|| name_field(&self.subject, "2.5.4.10")).unwrap_or_else(|| "(no name)".into())
    }

    pub fn organisation(&self) -> Option<String> {
        name_field(&self.subject, "2.5.4.10")
    }

    pub fn issuer_name(&self) -> String {
        name_field(&self.issuer, "2.5.4.3").or_else(|| name_field(&self.issuer, "2.5.4.10")).unwrap_or_else(|| "(no name)".into())
    }
}

/// One attribute of a directory name (`2.5.4.3`, the common name).
pub fn name_field(name: &[u8], oid: &str) -> Option<String> {
    let n = der::parse(name).ok()?;
    for rdn in n.children().ok()? {
        for atv in rdn.children().ok()? {
            let mut r = atv.reader();
            if r.next().ok()?.oid().ok()? == oid {
                return Some(der::text(&r.next().ok()?));
            }
        }
    }
    None
}

pub fn hex_upper(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}
