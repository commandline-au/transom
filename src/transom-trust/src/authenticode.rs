//! Checking a Windows program's Authenticode signature (docs/security.md,
//! "The first-run check"): the file's hash against the one signed, the
//! signature against the publisher's certificate, and that certificate's
//! chain to a root this computer trusts for code signing, at the time a
//! time-stamping service vouches it was signed (or now, without one).
//! Nothing is fetched: revocation isn't checked (no network, by design).

use crate::der::{self, OCTET_STRING, OID, Reader, Result as DResult, SEQUENCE, SET, Tlv};
use crate::store::{self, Anchor, Store, Want};
use crate::x509::{self, Cert, Hash};
use std::io::{Read, Seek};
use std::path::Path;

pub const SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
pub const SPC_INDIRECT_DATA: &str = "1.3.6.1.4.1.311.2.1.4";
pub const CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
pub const MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
pub const SIGNING_TIME: &str = "1.2.840.113549.1.9.5";
pub const COUNTER_SIGNATURE: &str = "1.2.840.113549.1.9.6";
pub const RFC3161_TIMESTAMP: &str = "1.3.6.1.4.1.311.3.3.1";
pub const NESTED_SIGNATURE: &str = "1.3.6.1.4.1.311.2.4.1";
pub const TST_INFO: &str = "1.2.840.113549.1.9.16.1.4";

/// What the check found.
#[derive(Debug, Clone, PartialEq)]
pub enum Signature {
    /// Signed, and the signature checks out to a trusted root (or a
    /// certificate an administrator listed).
    Valid(Signed),
    /// No signature at all.
    Unsigned,
    /// A signature that doesn't check out, and why.
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signed {
    /// The publisher: the signing certificate's common name.
    pub publisher: String,
    pub organisation: Option<String>,
    /// Who issued the publisher's certificate.
    pub issuer: String,
    /// The root (or listed certificate) the chain ends at.
    pub anchor: Anchor,
    /// When a time-stamping service says it was signed, if one did.
    pub timestamp: Option<i64>,
    /// SHA-256 fingerprints of the chain, the publisher's first.
    pub chain: Vec<String>,
}

impl Signature {
    pub fn word(&self) -> &'static str {
        match self {
            Signature::Valid(_) => "signed",
            Signature::Unsigned => "unsigned",
            Signature::Invalid(_) => "invalid",
        }
    }
}

/// Checks the program at `path`.
pub fn check_file(path: &Path, store: &Store, now: i64) -> Signature {
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return Signature::Invalid(format!("it can't be read: {e}")),
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut magic = [0u8; 8];
    if f.read_exact(&mut magic).is_ok() && crate::msi::is_msi(&magic) {
        return match std::fs::read(path) {
            Ok(d) => check_msi(&d, store, now),
            Err(e) => Signature::Invalid(format!("it can't be read: {e}")),
        };
    }
    check(&mut f, len, store, now)
}

/// A Windows Installer package's signature.
pub fn check_msi(data: &[u8], store: &Store, now: i64) -> Signature {
    let cfb = match crate::msi::Cfb::parse(data) {
        Ok(c) => c,
        Err(e) => return Signature::Invalid(e),
    };
    let Some(blob) = cfb.signature() else { return Signature::Unsigned };
    let mut queue = vec![blob];
    let mut first_error = None;
    while let Some(b) = queue.pop() {
        match verify_pkcs7(&b, |h| cfb.hash(h), store, now) {
            Ok(s) => return Signature::Valid(s),
            Err((e, nested)) => {
                first_error.get_or_insert(e);
                queue.extend(nested);
            }
        }
    }
    Signature::Invalid(first_error.unwrap_or_else(|| "it doesn't check out".into()))
}

pub fn check<R: Read + Seek>(f: &mut R, len: u64, store: &Store, now: i64) -> Signature {
    let mut head = vec![0u8; len.min(64 * 1024) as usize];
    if f.seek(std::io::SeekFrom::Start(0)).and_then(|_| f.read_exact(&mut head)).is_err() {
        return Signature::Invalid("it can't be read".into());
    }
    let layout = match crate::pe::layout(&head, len) {
        Ok(l) => l,
        Err(e) => return Signature::Invalid(e),
    };
    let Some((at, size)) = layout.table else { return Signature::Unsigned };
    if at + size != len {
        // Bytes after the signature aren't covered by it (a way to slip
        // content into a signed file: Windows' own strict check refuses them).
        return Signature::Invalid("the file has data after its signature".into());
    }
    let mut table = vec![0u8; size as usize];
    if f.seek(std::io::SeekFrom::Start(at)).and_then(|_| f.read_exact(&mut table)).is_err() {
        return Signature::Invalid("its signature can't be read".into());
    }
    let sigs = crate::pe::signatures(&table);
    if sigs.is_empty() {
        return Signature::Invalid("its signature is of an unknown kind".into());
    }
    let mut first_error = None;
    for blob in &sigs {
        // The signature, and any nested in it (dual SHA-1 and SHA-256
        // signing puts the second inside the first).
        let mut queue = vec![blob.clone()];
        while let Some(b) = queue.pop() {
            match verify_pkcs7(&b, |h| crate::pe::hash(f, &layout, h).map_err(|e| e.to_string()), store, now) {
                Ok(s) => return Signature::Valid(s),
                Err((e, nested)) => {
                    first_error.get_or_insert(e);
                    queue.extend(nested);
                }
            }
        }
    }
    Signature::Invalid(first_error.unwrap_or_else(|| "it doesn't check out".into()))
}

struct SignerInfo<'a> {
    issuer: &'a [u8],
    serial: Vec<u8>,
    /// For CMS signers named by key id (RFC 3161 tokens).
    key_id: Option<&'a [u8]>,
    digest: Hash,
    signed_attrs: Option<Tlv<'a>>,
    sig_alg: String,
    signature: &'a [u8],
    unsigned_attrs: Option<Tlv<'a>>,
}

fn signer_info<'a>(t: &Tlv<'a>) -> DResult<SignerInfo<'a>> {
    let mut r = t.expect(SEQUENCE, "a signer")?.reader();
    r.next()?;
    let id = r.next()?;
    let (issuer, serial, key_id) = match id.tag {
        SEQUENCE => {
            let mut ir = id.reader();
            let issuer = ir.expect(SEQUENCE, "the signer's issuer")?.raw;
            let serial = der::uint_bytes(ir.expect(der::INTEGER, "the signer's serial")?.value).to_vec();
            (issuer, serial, None)
        }
        t if t == der::ctx_prim(0) => (&[][..], Vec::new(), Some(id.value)),
        _ => return der::err("the signer isn't named"),
    };
    let digest_oid = x509::alg_oid(&r.next()?)?;
    let digest = Hash::from_oid(&digest_oid).ok_or_else(|| der::Error(format!("digest {digest_oid} isn't supported")))?;
    let signed_attrs = r.optional(der::ctx(0))?;
    let sig_alg = x509::alg_oid(&r.next()?)?;
    let signature = r.expect(OCTET_STRING, "the signature")?.value;
    let unsigned_attrs = r.optional(der::ctx(1))?;
    Ok(SignerInfo { issuer, serial, key_id, digest, signed_attrs, sig_alg, signature, unsigned_attrs })
}

/// The values of an attribute in a [0] or [1] attribute set.
fn attr<'a>(set: &Option<Tlv<'a>>, oid: &str) -> Vec<Tlv<'a>> {
    let Some(s) = set else { return Vec::new() };
    let mut out = Vec::new();
    for a in s.children().unwrap_or_default() {
        let mut r = a.reader();
        if r.next().ok().and_then(|o| o.oid().ok()).as_deref() == Some(oid) {
            if let Ok(vals) = r.next() {
                out.extend(vals.children().unwrap_or_default());
            }
        }
    }
    out
}

/// Checks a signer's signature over `content` (its signed attributes'
/// message digest must be the content's hash) with `cert`'s key.
fn check_signer(si: &SignerInfo, content: &[u8], cert: &Cert) -> Result<(), String> {
    let hash = x509::sig_hash(&si.sig_alg, Some(si.digest)).map_err(|e| e.0)?;
    match &si.signed_attrs {
        Some(attrs) => {
            let md = attr(&si.signed_attrs, MESSAGE_DIGEST);
            let md = md.first().filter(|t| t.tag == OCTET_STRING).ok_or("the signature has no message digest")?;
            if md.value != si.digest.digest(content).as_slice() {
                return Err("the signed content doesn't match the signature".into());
            }
            // Signed as a SET (DER), though stored with the [0] tag.
            let mut msg = attrs.raw.to_vec();
            msg[0] = SET;
            cert.key.verify(hash, &msg, si.signature).map_err(|e| e.0)
        }
        None => cert.key.verify(hash, content, si.signature).map_err(|e| e.0),
    }
}

fn find_cert<'c>(si: &SignerInfo, certs: &'c [Cert]) -> Option<&'c Cert> {
    certs.iter().find(|c| match si.key_id {
        Some(k) => c.subject_key_id.as_deref() == Some(k),
        None => c.issuer == si.issuer && c.serial == si.serial,
    })
}

fn certificates(set: Option<Tlv>) -> Vec<Cert> {
    set.map(|s| s.children().unwrap_or_default().iter().filter(|c| c.tag == SEQUENCE).filter_map(|c| Cert::parse(c.raw).ok()).collect()).unwrap_or_default()
}

/// A SignedData's parts: (content type, content bytes as signed,
/// certificates, signers).
fn signed_data<'a>(blob: &'a [u8]) -> DResult<(String, Tlv<'a>, Vec<Cert>, Vec<Tlv<'a>>)> {
    let ci = der::parse(blob)?.expect(SEQUENCE, "a signature")?;
    let mut r = ci.reader();
    if r.next()?.oid()? != SIGNED_DATA {
        return der::err("it isn't a signed-data signature");
    }
    let sd = der::parse(r.expect(der::ctx(0), "the signed data")?.value)?.expect(SEQUENCE, "the signed data")?;
    let mut s = sd.reader();
    s.next()?;
    s.expect(SET, "the digest algorithms")?;
    let content_info = s.expect(SEQUENCE, "the signed content")?;
    let mut cr = content_info.reader();
    let ctype = cr.expect(OID, "the content type")?.oid()?;
    let content = der::parse(cr.expect(der::ctx(0), "the content")?.value)?;
    let certs = certificates(s.optional(der::ctx(0))?);
    s.optional(der::ctx(1))?;
    let signers = s.expect(SET, "the signers")?.children()?;
    Ok((ctype, content, certs, signers))
}

type Fail = (String, Vec<Vec<u8>>);

/// Checks one Authenticode PKCS #7 signature; on failure, says why and
/// hands back any signatures nested in it.
fn verify_pkcs7(blob: &[u8], file_hash: impl FnOnce(Hash) -> Result<Vec<u8>, String>, store: &Store, now: i64) -> Result<Signed, Fail> {
    let bad = |e: String| (e, Vec::new());
    let (ctype, content, certs, signers) = signed_data(blob).map_err(|e| bad(format!("its signature can't be read ({e})")))?;
    if ctype != SPC_INDIRECT_DATA {
        return Err(bad("it isn't an Authenticode signature".into()));
    }
    let si_tlv = signers.first().ok_or_else(|| bad("the signature has no signer".into()))?;
    let si = signer_info(si_tlv).map_err(|e| bad(format!("its signer can't be read ({e})")))?;
    let nested: Vec<Vec<u8>> = attr(&si.unsigned_attrs, NESTED_SIGNATURE).iter().map(|t| t.raw.to_vec()).collect();
    let fail = |e: &str| (e.to_string(), nested.clone());
    // The file's hash, as the signature states it.
    let mut ir = content.expect(SEQUENCE, "the signed content").map_err(|e| fail(&e.0))?.reader();
    ir.next().map_err(|e| fail(&e.0))?;
    let digest_info = ir.expect(SEQUENCE, "the file's hash").map_err(|e| fail(&e.0))?;
    let mut dr = digest_info.reader();
    let h_oid = dr.next().and_then(|t| x509::alg_oid(&t)).map_err(|e| fail(&e.0))?;
    let stated = dr.expect(OCTET_STRING, "the file's hash").map_err(|e| fail(&e.0))?.value;
    let h = Hash::from_oid(&h_oid).ok_or_else(|| fail(&format!("the file's hash ({h_oid}) isn't of a supported kind")))?;
    let actual = file_hash(h).map_err(|e| fail(&e))?;
    if actual != stated {
        return Err(fail("the file has been changed since it was signed"));
    }
    // The signer's signature over that content (its value, without the
    // SEQUENCE's own tag and length, as Authenticode signs it).
    let cert = find_cert(&si, &certs).ok_or_else(|| fail("the publisher's certificate isn't in the signature"))?;
    check_signer(&si, content.value, cert).map_err(|e| fail(&format!("the signature doesn't check out: {e}")))?;
    // When it was signed, if a time-stamping service vouches.
    let timestamp = timestamp(&si, &certs, store, now);
    let lifetime = cert.eku.as_ref().is_some_and(|e| e.iter().any(|u| u == x509::EKU_LIFETIME_SIGNING));
    let at = match timestamp {
        Some(t) if !lifetime => t,
        _ => now,
    };
    let (anchor, path) = store::chain(cert, &certs, &store.code_roots, &store.pinned, &Want { usage: x509::EKU_CODE_SIGNING, at }).map_err(|e| fail(&e))?;
    Ok(Signed {
        publisher: cert.name(),
        organisation: cert.organisation(),
        issuer: cert.issuer_name(),
        anchor,
        timestamp,
        chain: path.iter().map(Cert::fingerprint).collect(),
    })
}

/// The time a time-stamping service vouches the signature was made: an
/// RFC 3161 token or an older PKCS #9 countersignature, each checked and
/// chained to a time-stamping root. None if there is none that checks out.
fn timestamp(si: &SignerInfo, certs: &[Cert], store: &Store, now: i64) -> Option<i64> {
    // RFC 3161: a signed TSTInfo whose message imprint is the hash of the
    // signer's signature.
    for tok in attr(&si.unsigned_attrs, RFC3161_TIMESTAMP) {
        let Ok((ctype, content, tcerts, signers)) = signed_data(tok.raw) else { continue };
        if ctype != TST_INFO || content.tag != OCTET_STRING {
            continue;
        }
        let Some(Ok(tsi)) = signers.first().map(signer_info) else { continue };
        let Some((gen_time, imprint_hash, imprint)) = tst_info(content.value) else { continue };
        if imprint != imprint_hash.digest(si.signature) {
            continue;
        }
        let mut pool = tcerts.clone();
        pool.extend(certs.iter().cloned());
        let Some(tsa) = find_cert(&tsi, &pool) else { continue };
        if check_signer(&tsi, content.value, tsa).is_err() {
            continue;
        }
        if store::chain(tsa, &pool, &store.time_roots, &store.pinned, &Want { usage: x509::EKU_TIME_STAMPING, at: gen_time }).is_ok() && gen_time <= now + 86400 {
            return Some(gen_time);
        }
    }
    // PKCS #9: a second signer over the signer's signature, with the time.
    for cs in attr(&si.unsigned_attrs, COUNTER_SIGNATURE) {
        let Ok(csi) = signer_info(&cs) else { continue };
        let Some(tsa) = find_cert(&csi, certs) else { continue };
        if check_signer(&csi, si.signature, tsa).is_err() {
            continue;
        }
        let Some(t) = attr(&csi.signed_attrs, SIGNING_TIME).first().and_then(|t| crate::time::parse(t).ok()) else { continue };
        if store::chain(tsa, certs, &store.time_roots, &store.pinned, &Want { usage: x509::EKU_TIME_STAMPING, at: t }).is_ok() && t <= now + 86400 {
            return Some(t);
        }
    }
    None
}

/// TSTInfo's genTime and message imprint.
fn tst_info(data: &[u8]) -> Option<(i64, Hash, Vec<u8>)> {
    let t = der::parse(data).ok()?;
    let mut r: Reader = t.reader();
    r.next().ok()?; // version
    r.next().ok()?; // policy
    let mi = r.next().ok()?;
    let mut m = mi.reader();
    let h = Hash::from_oid(&x509::alg_oid(&m.next().ok()?).ok()?)?;
    let imprint = m.next().ok()?.value.to_vec();
    r.next().ok()?; // serial
    let gen_time = crate::time::parse(&r.next().ok()?).ok()?;
    Some((gen_time, h, imprint))
}
