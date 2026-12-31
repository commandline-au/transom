//! Signing with a key kept as a file (development builds) or on a YubiKey
//! (releases; docs/updates.md, Signing keys).
//!
//! A YubiKey never gives its private key out, and neither this container nor
//! WSL reaches the PC's USB ports. So tbuild leaves what needs a signature
//! in /work/sign, and tools/yubikey-sign, a window on the Windows side, has
//! the YubiKey sign it and puts the signature back. Every signature is
//! checked here against the key's public half before it is used.
//!
//! A request is two files, ID.data (the bytes to sign) and ID.req:
//!
//! ```ini
//! name = secureboot-release       ; the key's name
//! slot = 9c                       ; where it is on the YubiKey
//! kind = rsa2048                  ; or ed25519
//! public = <hex>                  ; RSA modulus, or Ed25519 public key
//! what = GRUB                     ; shown in the window
//! ```
//!
//! and its answer is ID.sig (the raw signature) or ID.no (why not).

use crate::util::{Ctx, Paths, R, bail, output, run};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use transom_config::updates::hex;

/// How long to wait for the YubiKey: someone has to open the window, type
/// the PIN and touch the key.
const WAIT: Duration = Duration::from_secs(30 * 60);

/// The most a YubiKey signs in one go with Ed25519, which signs the message
/// itself and not a hash of it (its command buffer is 3072 bytes, less the
/// command's own few). An update's manifest is about 2100.
const MOST: usize = 3000;

const SBSIGN: &str = "/usr/lib/systemd/systemd-sbsign";

/// The algorithms used, and what checks their signatures.
enum Public<'a> {
    /// RSA 2048 with SHA-256 (PKCS#1 v1.5): the certificate it is in.
    Rsa(&'a Path),
    /// As `Rsa`, with a bare public key (PEM).
    RsaPem(&'a Path),
    Ed25519(VerifyingKey),
}

fn secret(paths: &Paths, name: &str, ext: &str) -> PathBuf {
    paths.work.join("secrets").join(format!("{name}.{ext}"))
}

/// Where a key is: /work/secrets/NAME.key, or on a YubiKey, which
/// /work/secrets/NAME.yubikey says (its slot, and an update key's public
/// half). Both at once is refused: it means a software copy was left behind.
enum Place {
    File(PathBuf),
    YubiKey { slot: String, public: Option<String> },
}

fn place(paths: &Paths, name: &str) -> R<Option<Place>> {
    let (key, yk) = (secret(paths, name, "key"), secret(paths, name, "yubikey"));
    match (key.exists(), yk.exists()) {
        (true, true) => bail!("{name} is on a YubiKey, but there is also {}: take it away (a release key has no software copy)", key.display()),
        (true, false) => Ok(Some(Place::File(key))),
        (false, false) => Ok(None),
        (false, true) => {
            let text = fs::read_to_string(&yk).ctx(|| format!("reading {}", yk.display()))?;
            let get = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim() == k).map(|(_, v)| v.trim().to_string());
            let slot = get("slot").ok_or_else(|| format!("{} names no slot", yk.display()))?;
            Ok(Some(Place::YubiKey { slot, public: get("public") }))
        }
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    (s.len() % 2 == 0 && s.is_ascii()).then(|| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect())?
}

fn random(n: usize) -> R<Vec<u8>> {
    let mut b = vec![0u8; n];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).ctx(|| "reading /dev/urandom".to_string())?;
    Ok(b)
}

/// Has the YubiKey sign `data`, and checks what comes back.
fn request(paths: &Paths, name: &str, slot: &str, public: &Public, data: &[u8], what: &str) -> R<Vec<u8>> {
    let (kind, public_hex) = match public {
        Public::Rsa(crt) => ("rsa2048", modulus(Command::new("openssl").args(["x509", "-noout", "-modulus", "-in"]).arg(crt))?),
        Public::RsaPem(pem) => ("rsa2048", modulus(Command::new("openssl").args(["rsa", "-pubin", "-noout", "-modulus", "-in"]).arg(pem))?),
        Public::Ed25519(k) => ("ed25519", hex(k.as_bytes())),
    };
    if kind == "ed25519" && data.len() > MOST {
        bail!("{what} is {} bytes: a YubiKey signs at most {MOST} with {name}", data.len());
    }
    let dir = paths.work.join("sign");
    fs::create_dir_all(&dir).ctx(|| format!("creating {}", dir.display()))?;
    let id = hex(&random(8)?);
    let at = |ext: &str| dir.join(format!("{id}.{ext}"));
    let clear = || {
        for ext in ["data", "req", "new", "sig", "no"] {
            let _ = fs::remove_file(at(ext));
        }
    };
    fs::write(at("data"), data).ctx(|| "writing a signing request".to_string())?;
    // Renamed into place, so the window never reads half a request.
    fs::write(at("new"), format!("name = {name}\nslot = {slot}\nkind = {kind}\npublic = {public_hex}\nwhat = {what}\n")).ctx(|| "writing a signing request".to_string())?;
    fs::rename(at("new"), at("req")).ctx(|| "writing a signing request".to_string())?;
    println!("tbuild: waiting for the YubiKey to sign {what} with {name} (tools/yubikey-sign)");
    let start = Instant::now();
    let answer = loop {
        if at("sig").exists() {
            break fs::read(at("sig")).ctx(|| "reading the signature".to_string());
        }
        if at("no").exists() {
            let why = fs::read_to_string(at("no")).unwrap_or_default();
            break Err(format!("{what} wasn't signed: {}", why.trim()));
        }
        if start.elapsed() > WAIT {
            break Err(format!("{what} wasn't signed in {} minutes: is tools/yubikey-sign open?", WAIT.as_secs() / 60));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let good = answer.and_then(|sig| check(public, data, &sig, &dir.join(&id)).map(|()| sig).map_err(|e| format!("{what}: the signature that came back isn't {name}'s ({e})")));
    clear();
    good
}

fn modulus(cmd: &mut Command) -> R<String> {
    let text = output(cmd)?;
    let m = text.trim().strip_prefix("Modulus=").ok_or("openssl gave no modulus: an RSA key is needed")?.to_ascii_lowercase();
    if m.len() != 512 {
        bail!("an RSA key of 2048 bits is needed, not {}", m.len() * 4);
    }
    Ok(m)
}

fn check(public: &Public, data: &[u8], sig: &[u8], tmp: &Path) -> R<()> {
    let pem = match public {
        Public::Ed25519(k) => {
            let sig = Signature::from_slice(sig).map_err(|_| format!("it is {} bytes, not 64", sig.len()))?;
            return k.verify(data, &sig).map_err(|_| "it doesn't match".to_string());
        }
        Public::RsaPem(p) => fs::read_to_string(p).ctx(|| format!("reading {}", p.display()))?,
        Public::Rsa(crt) => output(Command::new("openssl").args(["x509", "-noout", "-pubkey", "-in"]).arg(crt))?,
    };
    let f = |ext: &str| tmp.with_extension(ext);
    let files = [(f("check-pem"), pem.as_bytes()), (f("check-sig"), sig), (f("check-data"), data)];
    for (p, b) in &files {
        fs::write(p, b).ctx(|| "checking a signature".to_string())?;
    }
    let ok = Command::new("openssl").args(["dgst", "-sha256", "-verify"]).arg(&files[0].0).arg("-signature").arg(&files[1].0).arg(&files[2].0).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    for (p, _) in &files {
        let _ = fs::remove_file(p);
    }
    if ok { Ok(()) } else { Err("it doesn't match".into()) }
}

// ---- Secure Boot (EFI programs) ----

/// The Secure Boot key EFI programs are signed with.
pub struct EfiKey {
    name: String,
    place: Place,
    crt: PathBuf,
}

/// The Secure Boot key images are signed with (TRANSOM_SECUREBOOT_KEY
/// names another than secureboot-dev), if made. One asked for by name has
/// to be there: a release must not come out unsigned without a word.
pub fn efi_key(paths: &Paths) -> R<Option<EfiKey>> {
    let asked = std::env::var("TRANSOM_SECUREBOOT_KEY").ok().filter(|n| !n.is_empty());
    let name = asked.clone().unwrap_or_else(|| "secureboot-dev".into());
    let crt = secret(paths, &name, "crt");
    match place(paths, &name)? {
        Some(place) if crt.exists() => Ok(Some(EfiKey { name, place, crt })),
        _ if asked.is_some() => Err(format!("TRANSOM_SECUREBOOT_KEY={name}: no such key with its certificate in {}", paths.work.join("secrets").display())),
        _ => Ok(None),
    }
}

impl EfiKey {
    /// Signs an EFI program in place. `what` says which, to whoever is
    /// holding the YubiKey.
    pub fn sign(&self, paths: &Paths, file: &Path, what: &str) -> R<()> {
        let Place::YubiKey { slot, .. } = &self.place else {
            let Place::File(key) = &self.place else { unreachable!() };
            return run(Command::new("sbsign").arg("--key").arg(key).arg("--cert").arg(&self.crt).arg("--output").arg(file).arg(file));
        };
        // In two halves: what is to be signed, then the signature put in.
        let (tbs, sig, new) = (file.with_extension("tbs"), file.with_extension("tbs-sig"), file.with_extension("signed"));
        let half = || {
            let mut c = Command::new(SBSIGN);
            c.arg("sign").arg("--certificate").arg(&self.crt);
            c
        };
        output(half().arg("--prepare-offline-signing").arg("--output").arg(&tbs).arg(file))?;
        let data = fs::read(&tbs).ctx(|| format!("reading {}", tbs.display()))?;
        fs::write(&sig, request(paths, &self.name, slot, &Public::Rsa(&self.crt), &data, what)?).ctx(|| "writing the signature".to_string())?;
        output(half().arg("--signed-data").arg(&tbs).arg("--signed-data-signature").arg(&sig).arg("--output").arg(&new).arg(file))?;
        output(Command::new("sbverify").arg("--cert").arg(&self.crt).arg(&new)).map_err(|e| format!("{what} was signed, but its signature doesn't check: {e}"))?;
        fs::rename(&new, file).ctx(|| format!("replacing {}", file.display()))?;
        let _ = fs::remove_file(&tbs);
        let _ = fs::remove_file(&sig);
        Ok(())
    }

    /// The certificate (DER) among an image's own (/usr/lib/transom/secureboot)
    /// that goes with this key: what people enrol in MokManager.
    pub fn certificate_in(&self, dir: &Path) -> R<PathBuf> {
        let der = Command::new("openssl").args(["x509", "-outform", "DER", "-in"]).arg(&self.crt).output().ctx(|| "running openssl".to_string())?.stdout;
        let mut all: Vec<PathBuf> = fs::read_dir(dir).ctx(|| format!("listing {}", dir.display()))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "cer")).collect();
        all.sort();
        all.into_iter().find(|p| !der.is_empty() && fs::read(p).is_ok_and(|b| b == der)).ok_or_else(|| format!("the image doesn't have {}'s certificate (in recipes/transom-init, usr/lib/transom/secureboot): nobody could enrol it", self.name))
    }
}

// ---- Updates (manifests) ----

/// Signs an update's manifest with the key TRANSOM_UPDATE_KEY names (else
/// `default`): the signature and the key's name, or None when there is no
/// development key. As for Secure Boot, a key asked for has to be there.
pub fn sign_manifest(paths: &Paths, default: &str, text: &[u8], what: &str) -> R<(String, Option<[u8; 64]>)> {
    let asked = std::env::var("TRANSOM_UPDATE_KEY").ok().filter(|n| !n.is_empty());
    let name = asked.clone().unwrap_or_else(|| default.into());
    let sig = match place(paths, &name)? {
        None if asked.is_some() => bail!("TRANSOM_UPDATE_KEY={name}: no such key in {}", paths.work.join("secrets").display()),
        None => None,
        Some(Place::File(p)) => {
            let seed = fs::read_to_string(&p).ok().and_then(|t| unhex(&t)).and_then(|b| <[u8; 32]>::try_from(b).ok()).ok_or_else(|| format!("{} isn't a key (64 hex digits)", p.display()))?;
            Some(SigningKey::from_bytes(&seed).sign(text).to_bytes())
        }
        Some(Place::YubiKey { slot, public }) => {
            let key = public.as_deref().and_then(unhex).and_then(|b| <[u8; 32]>::try_from(b).ok()).and_then(|b| VerifyingKey::from_bytes(&b).ok()).ok_or_else(|| format!("{name}.yubikey has no public key (64 hex digits)"))?;
            let sig = request(paths, &name, &slot, &Public::Ed25519(key), text, what)?;
            Some(<[u8; 64]>::try_from(sig).map_err(|_| "the signature isn't 64 bytes".to_string())?)
        }
    };
    Ok((name, sig))
}

// ---- Making keys known ----

/// `tbuild keygen NAME --public=FILE.pem [--slot=XX]`: a key made on a
/// YubiKey, from its public half. Makes the key sign something (so it is
/// known to work before a release needs it), and writes NAME.yubikey and,
/// for Secure Boot, the certificate: NAME.crt and NAME.cer.
pub fn adopt(paths: &Paths, name: &str, pem: &Path, slot: Option<&str>) -> R<()> {
    if place(paths, name)?.is_some() {
        bail!("there is a key named {name} already, in {}", paths.work.join("secrets").display());
    }
    let secureboot = name.starts_with("secureboot-");
    let slot = slot.unwrap_or(if secureboot { "9c" } else { "9a" }).to_ascii_lowercase();
    if !matches!(slot.as_str(), "9a" | "9c" | "9d" | "9e") {
        bail!("--slot={slot}: a YubiKey's slots are 9a, 9c, 9d and 9e");
    }
    let secrets = paths.work.join("secrets");
    fs::create_dir_all(&secrets).ctx(|| "creating secrets".to_string())?;
    if secureboot {
        let der = certificate(paths, name, pem, &slot)?;
        let (crt, cer) = (secret(paths, name, "crt"), secret(paths, name, "cer"));
        fs::write(&cer, &der).ctx(|| format!("writing {}", cer.display()))?;
        run(Command::new("openssl").args(["x509", "-inform", "DER", "-in"]).arg(&cer).arg("-out").arg(&crt))?;
        fs::write(secret(paths, name, "yubikey"), format!("slot = {slot}\n")).ctx(|| "writing the key's place".to_string())?;
        println!("{}", cer.display());
    } else {
        // A public key file's DER ends with the key itself, after 12 bytes
        // that say it is Ed25519.
        let der = Command::new("openssl").args(["pkey", "-pubin", "-outform", "DER", "-in"]).arg(pem).output().ctx(|| "running openssl".to_string())?.stdout;
        let key = der.strip_prefix(&[0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00]).and_then(|k| <[u8; 32]>::try_from(k).ok()).and_then(|k| VerifyingKey::from_bytes(&k).ok()).ok_or_else(|| format!("{} isn't an Ed25519 public key", pem.display()))?;
        // As long as a signature may have to be, and nothing like a manifest.
        let mut text = format!("Transom key check: {name}, {}\n", hex(&random(8)?)).into_bytes();
        text.resize(MOST, b'.');
        request(paths, name, &slot, &Public::Ed25519(key), &text, "a key check")?;
        fs::write(secret(paths, name, "yubikey"), format!("slot = {slot}\npublic = {}\n", hex(key.as_bytes()))).ctx(|| "writing the key's place".to_string())?;
        println!("{}", hex(key.as_bytes()));
    }
    Ok(())
}

/// `tbuild keycheck`: has both keys a build would use sign something, so a
/// key that doesn't work is found before the build and not at its end, and
/// says whether the repository's images would trust them.
pub fn keycheck(paths: &Paths, default: &str) -> R<()> {
    let files = paths.repo.join("recipes/transom-init/files/usr/lib/transom");
    let efi = efi_key(paths)?.ok_or("there is no Secure Boot key (tbuild keygen secureboot-dev)")?;
    let tmp = paths.work.join("tmp").join(format!("keycheck-{}.efi", hex(&random(4)?)));
    fs::create_dir_all(tmp.parent().unwrap()).ctx(|| "creating tmp".to_string())?;
    fs::copy(crate::image::UKI_STUB, &tmp).ctx(|| "copying a program to sign".to_string())?;
    let signed = efi.sign(paths, &tmp, "a key check (a small program)").and_then(|()| output(Command::new("sbverify").arg("--cert").arg(&efi.crt).arg(&tmp)));
    let _ = fs::remove_file(&tmp);
    signed?;
    println!("Secure Boot: {} signs. {}", efi.name, match efi.certificate_in(&files.join("secureboot")) {
        Ok(p) => format!("Images carry its certificate ({}).", p.file_name().unwrap_or_default().to_string_lossy()),
        Err(e) => format!("NOT READY: {e}."),
    });
    let text = format!("Transom key check {}\n", hex(&random(8)?)).into_bytes();
    let (name, sig) = sign_manifest(paths, default, &text, "a key check")?;
    let sig = sig.ok_or_else(|| format!("there is no update key {name} (tbuild keygen {name})"))?;
    println!("Updates: {name} signs. {}", match transom_config::updates::verify(&text, &hex(&sig), &files.join("update-keys")) {
        Ok(p) => format!("Images trust it ({p}.pub)."),
        Err(_) => "NOT READY: images don't trust it (in recipes/transom-init, usr/lib/transom/update-keys).".to_string(),
    });
    Ok(())
}

/// What a Secure Boot certificate is called (its subject and issuer).
pub fn certificate_name(name: &str) -> String {
    format!("/CN=Transom Secure Boot ({})/O=Transom/", name.trim_start_matches("secureboot-"))
}

/// A self-signed certificate (DER) for a key on a YubiKey. openssl makes it
/// with a key thrown away afterwards; then its signature is replaced by the
/// YubiKey's.
fn certificate(paths: &Paths, name: &str, pem: &Path, slot: &str) -> R<Vec<u8>> {
    let tmp = paths.work.join("tmp").join(format!("cert-{}", hex(&random(4)?)));
    fs::create_dir_all(&tmp).ctx(|| format!("creating {}", tmp.display()))?;
    let made = (|| {
        let (key, ext, der) = (tmp.join("key"), tmp.join("ext"), tmp.join("der"));
        output(Command::new("openssl").args(["genrsa", "-out"]).arg(&key).arg("2048"))?;
        fs::write(&ext, "basicConstraints = critical, CA:TRUE\nsubjectKeyIdentifier = hash\nextendedKeyUsage = codeSigning\n").ctx(|| "writing certificate details".to_string())?;
        output(Command::new("openssl").args(["x509", "-new", "-sha256", "-days", "10950", "-subj", &certificate_name(name), "-extfile"]).arg(&ext).arg("-force_pubkey").arg(pem).arg("-signkey").arg(&key).args(["-outform", "DER", "-out"]).arg(&der))?;
        let c = fs::read(&der).ctx(|| "reading the certificate".to_string())?;
        let (tbs, alg) = halves(&c).ok_or("openssl made a certificate that can't be read")?;
        let sig = request(paths, name, slot, &Public::RsaPem(pem), tbs, "its own certificate")?;
        let mut bits = vec![0u8];
        bits.extend(&sig);
        Ok(tlv(0x30, &[tbs, alg, &tlv(0x03, &bits)].concat()))
    })();
    let _ = fs::remove_dir_all(&tmp);
    made
}

/// One DER element: its whole length, and where its content starts.
fn element(b: &[u8]) -> Option<(usize, usize)> {
    let first = *b.get(1)? as usize;
    let (len, head) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        (b.get(2..2 + n)?.iter().fold(0, |a, x| a << 8 | *x as usize), 2 + n)
    };
    (head + len <= b.len()).then_some((head + len, head))
}

/// A certificate's signed part and its algorithm, as they are in the file.
fn halves(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let inner = &cert[element(cert)?.1..];
    let (tbs, rest) = inner.split_at(element(inner)?.0);
    Some((tbs, &rest[..element(rest)?.0]))
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    match content.len() {
        n @ 0..0x80 => v.push(n as u8),
        n @ 0x80..0x100 => v.extend([0x81, n as u8]),
        n => v.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    v.extend(content);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for tools/yubikey-sign and the YubiKey: answers every
    /// request with the software keys given, until `stop` is dropped.
    struct Window {
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<Vec<String>>>,
    }

    impl Window {
        fn open(dir: PathBuf, rsa: PathBuf, ed: SigningKey) -> Window {
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let s = stop.clone();
            let thread = std::thread::spawn(move || {
                let mut seen = Vec::new();
                while !s.load(std::sync::atomic::Ordering::Relaxed) {
                    for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
                        let req = e.path();
                        if req.extension().is_none_or(|x| x != "req") || req.with_extension("sig").exists() {
                            continue;
                        }
                        let Ok(text) = fs::read_to_string(&req) else { continue };
                        let data = fs::read(req.with_extension("data")).unwrap();
                        let sig = if text.contains("kind = ed25519") {
                            ed.sign(&data).to_bytes().to_vec()
                        } else {
                            Command::new("openssl").args(["dgst", "-sha256", "-sign"]).arg(&rsa).arg(req.with_extension("data")).output().unwrap().stdout
                        };
                        fs::write(req.with_extension("new-sig"), sig).unwrap();
                        seen.push(text);
                        fs::rename(req.with_extension("new-sig"), req.with_extension("sig")).unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                seen
            });
            Window { stop, thread: Some(thread) }
        }
        fn close(mut self) -> Vec<String> {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            self.thread.take().unwrap().join().unwrap()
        }
    }

    fn area(name: &str) -> Paths {
        let work = std::env::temp_dir().join(format!("tbuild-signing-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(work.join("secrets")).unwrap();
        fs::create_dir_all(work.join("sign")).unwrap();
        Paths { repo: work.clone(), extra: None, work }
    }

    fn pem(key: &Path) -> PathBuf {
        let p = key.with_extension("pem");
        assert!(Command::new("openssl").args(["pkey", "-pubout", "-in"]).arg(key).arg("-out").arg(&p).status().unwrap().success());
        p
    }

    fn genrsa(p: &Path) {
        output(Command::new("openssl").args(["genrsa", "-out"]).arg(p).arg("2048")).unwrap();
    }

    fn ed_pem(paths: &Paths, k: &SigningKey) -> PathBuf {
        let mut der = vec![0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
        der.extend(k.verifying_key().as_bytes());
        let (d, p) = (paths.work.join("ed.der"), paths.work.join("ed.pem"));
        fs::write(&d, der).unwrap();
        output(Command::new("openssl").args(["pkey", "-pubin", "-inform", "DER", "-in"]).arg(&d).arg("-out").arg(&p)).unwrap();
        p
    }

    #[test]
    fn keys_on_a_yubikey() {
        if !Path::new(SBSIGN).exists() || !Path::new(crate::image::UKI_STUB).exists() {
            eprintln!("no systemd-sbsign here: not tested");
            return;
        }
        let paths = area("yubikey");
        let rsa = paths.work.join("rsa");
        genrsa(&rsa);
        let ed = SigningKey::from_bytes(&[7; 32]);
        let window = Window::open(paths.work.join("sign"), rsa.clone(), ed.clone());

        // The Secure Boot key's certificate, signed by itself.
        adopt(&paths, "secureboot-test", &pem(&rsa), None).unwrap();
        let crt = secret(&paths, "secureboot-test", "crt");
        output(Command::new("openssl").args(["verify", "-check_ss_sig", "-CAfile"]).arg(&crt).arg(&crt)).unwrap();
        let text = output(Command::new("openssl").args(["x509", "-noout", "-text", "-in"]).arg(&crt)).unwrap();
        assert!(text.contains("Transom Secure Boot (test)") && text.contains("Code Signing"), "{text}");

        // An EFI program.
        let efi = paths.work.join("a.efi");
        fs::copy(crate::image::UKI_STUB, &efi).unwrap();
        let key = EfiKey { name: "secureboot-test".into(), place: place(&paths, "secureboot-test").unwrap().unwrap(), crt: crt.clone() };
        key.sign(&paths, &efi, "a program").unwrap();
        output(Command::new("sbverify").arg("--cert").arg(&crt).arg(&efi)).unwrap();
        assert_eq!(fs::read_dir(&paths.work).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("a.")).count(), 1);

        // An image has to carry the certificate.
        let certs = paths.work.join("certs");
        fs::create_dir_all(&certs).unwrap();
        fs::write(certs.join("dev.cer"), b"another").unwrap();
        assert!(key.certificate_in(&certs).unwrap_err().contains("nobody could enrol it"));
        fs::copy(secret(&paths, "secureboot-test", "cer"), certs.join("release.cer")).unwrap();
        assert!(key.certificate_in(&certs).unwrap().ends_with("release.cer"));

        // The update key, and a manifest.
        adopt(&paths, "update-test", &ed_pem(&paths, &ed), None).unwrap();
        let (name, sig) = sign_manifest(&paths, "update-test", b"[update]\n", "an update").unwrap();
        assert_eq!(name, "update-test");
        ed.verifying_key().verify(b"[update]\n", &Signature::from_bytes(&sig.unwrap())).unwrap();
        let long = sign_manifest(&paths, "update-test", &vec![b'a'; MOST + 1], "a long one").unwrap_err();
        assert!(long.contains("at most 3000"), "{long}");

        // A name already used, and a software copy left beside it.
        assert!(adopt(&paths, "update-test", &paths.work.join("ed.pem"), None).unwrap_err().contains("already"));
        fs::write(secret(&paths, "update-test", "key"), "00").unwrap();
        assert!(sign_manifest(&paths, "update-test", b"x", "x").unwrap_err().contains("no software copy"));

        let seen = window.close();
        assert_eq!(seen.len(), 4, "{seen:?}");
        assert!(seen[0].contains("slot = 9c") && seen[2].contains("slot = 9a"), "{seen:?}");
        assert_eq!(fs::read_dir(paths.work.join("sign")).unwrap().count(), 0, "requests are cleared away");
        fs::remove_dir_all(&paths.work).unwrap();
    }

    #[test]
    fn another_keys_signature_is_refused() {
        let paths = area("wrong");
        let (rsa, other) = (paths.work.join("rsa"), paths.work.join("other"));
        genrsa(&rsa);
        genrsa(&other);
        let window = Window::open(paths.work.join("sign"), other, SigningKey::from_bytes(&[9; 32]));
        let e = adopt(&paths, "secureboot-test", &pem(&rsa), None).unwrap_err();
        assert!(e.contains("isn't secureboot-test's"), "{e}");
        let e = adopt(&paths, "update-test", &ed_pem(&paths, &SigningKey::from_bytes(&[7; 32])), None).unwrap_err();
        assert!(e.contains("isn't update-test's"), "{e}");
        assert!(place(&paths, "secureboot-test").unwrap().is_none() && place(&paths, "update-test").unwrap().is_none());
        window.close();
        fs::remove_dir_all(&paths.work).unwrap();
    }

    #[test]
    fn a_refusal_says_why() {
        let paths = area("no");
        let dir = paths.work.join("sign");
        let t = std::thread::spawn(move || loop {
            if let Some(r) = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "req")) {
                fs::write(r.with_extension("no"), "the window was closed\n").unwrap();
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        });
        let e = adopt(&paths, "update-test", &ed_pem(&paths, &SigningKey::from_bytes(&[7; 32])), None).unwrap_err();
        assert!(e.contains("wasn't signed: the window was closed"), "{e}");
        t.join().unwrap();
        fs::remove_dir_all(&paths.work).unwrap();
    }
}
