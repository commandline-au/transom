//! The installed system's side of an image (roadmap step 14; docs/updates.md):
//! each image carries its slot entry (transom/slot.cfg) and a signed
//! manifest (transom/manifest.ini, .sig) listing the files a slot holds;
//! `tbuild update <name>` lays them out as an update folder, and
//! `tbuild keygen <name>` makes a signing key.

use crate::util::{Ctx, Paths, R, sha256_file};
use crate::signing;
use ed25519_dalek::SigningKey;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use transom_config::updates::{FileEntry, Manifest, hex};

/// The key images are signed with unless TRANSOM_UPDATE_KEY names another
/// (in /work/secrets, never in the repository).
pub const DEFAULT_KEY: &str = "update-dev";

fn key_path(paths: &Paths, name: &str) -> PathBuf {
    paths.work.join("secrets").join(format!("{name}.key"))
}

/// `tbuild keygen <name>`: a new signing key in /work/secrets/<name>.key;
/// prints the public half, which goes in /usr/lib/transom/update-keys.
pub fn keygen(paths: &Paths, name: &str) -> R<()> {
    if name.starts_with("secureboot-") {
        return secureboot_keygen(paths, name);
    }
    let p = key_path(paths, name);
    if p.exists() {
        return Err(format!("{} already exists", p.display()));
    }
    let mut seed = [0u8; 32];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed)).ctx(|| "reading /dev/urandom".to_string())?;
    fs::create_dir_all(p.parent().unwrap()).ctx(|| "creating secrets".to_string())?;
    use std::os::unix::fs::OpenOptionsExt;
    use std::io::Write;
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p).ctx(|| format!("creating {}", p.display()))?;
    writeln!(f, "{}", hex(&seed)).ctx(|| "writing key".to_string())?;
    println!("{}", hex(SigningKey::from_bytes(&seed).verifying_key().as_bytes()));
    Ok(())
}

/// `tbuild keygen secureboot-<name>`: a Secure Boot key (RSA 2048, what
/// shim takes for a Machine Owner Key) and its certificate, valid 30 years:
/// /work/secrets/<name>.key and .crt; the certificate's DER form, printed,
/// goes in /usr/lib/transom/secureboot (docs/updates.md).
fn secureboot_keygen(paths: &Paths, name: &str) -> R<()> {
    let key = paths.work.join("secrets").join(format!("{name}.key"));
    let crt = paths.work.join("secrets").join(format!("{name}.crt"));
    let der = paths.work.join("secrets").join(format!("{name}.cer"));
    if key.exists() {
        return Err(format!("{} already exists", key.display()));
    }
    fs::create_dir_all(key.parent().unwrap()).ctx(|| "creating secrets".to_string())?;
    let who = signing::certificate_name(name);
    let ok = std::process::Command::new("openssl")
        .args(["req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256", "-days", "10950", "-subj", &who, "-addext", "extendedKeyUsage=codeSigning", "-keyout"])
        .arg(&key)
        .arg("-out")
        .arg(&crt)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
        && std::process::Command::new("openssl").args(["x509", "-outform", "DER", "-in"]).arg(&crt).arg("-out").arg(&der).status().is_ok_and(|s| s.success());
    if !ok {
        return Err("openssl couldn't make the key".into());
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).ctx(|| "protecting the key".to_string())?;
    println!("{}", der.display());
    Ok(())
}

pub struct Slot<'a> {
    pub cmdline: &'a str,
    pub roothash: &'a str,
    pub salt: &'a str,
    pub blocks: u64,
    /// " transom.nonfree.roothash=..." or empty.
    pub nonfree: &'a str,
    /// Microcode images in boot/ ("intel-ucode.img ..."), loaded first.
    pub ucode: &'a [String],
}

/// Writes transom/slot.cfg and the signed manifest into an image's tree.
pub fn write_slot(paths: &Paths, out: &Path, name: &str, version: &str, edition: &str, serial: u64, s: &Slot) -> R<()> {
    let ucode: String = s.ucode.iter().map(|u| format!("/transom/$slot/{u} ")).collect();
    let line = |nonfree: &str| {
        format!(
            "linux /transom/$slot/vmlinuz {} transom.label={} transom.slot=/transom/$slot transom.onfail=reboot transom.roothash={} transom.salt={} transom.blocks={}{nonfree} $transom_extra",
            s.cmdline,
            transom_config::updates::SYSTEM_LABEL,
            s.roothash,
            s.salt,
            s.blocks
        )
    };
    let cfg = format!(
        "# This image's boot entry in an installed Transom (docs/updates.md), written by\n\
         # tbuild. GRUB sets $slot (A or B) first, and $nonfree = no to leave out the\n\
         # non-free firmware pack and microcode, $transom_extra to add to the kernel's\n\
         # command line (nomodeset: basic graphics). The root hash is what makes the slot's\n\
         # system image trustworthy.\n\
         if [ \"$nonfree\" != no ]; then\n\
         \x20   {}\n\
         \x20   initrd {ucode}/transom/$slot/initramfs.img\n\
         else\n\
         \x20   {}\n\
         \x20   initrd /transom/$slot/initramfs.img\n\
         fi\n",
        line(s.nonfree),
        line("")
    );
    fs::write(out.join("transom/slot.cfg"), cfg).ctx(|| "writing slot.cfg".to_string())?;
    // The slot's own boot menu entries (an installed system's menu sources
    // menu.cfg from its slot): the memory test, when the image has it.
    let memtest = out.join("boot/memtest.efi").is_file() && out.join("boot/memtest.bin").is_file();
    let mut menu = String::from("# Boot menu entries this slot brings (docs/updates.md), written by tbuild.\n");
    if memtest {
        menu.push_str(
            "menuentry \"Memory test (memtest86+)\" {\n\
             \x20   if [ \"$grub_platform\" = efi ]; then\n\
             \x20       linux /transom/$slot/memtest.efi\n\
             \x20   else\n\
             \x20       linux /transom/$slot/memtest.bin\n\
             \x20   fi\n\
             }\n",
        );
    }
    // Start over (R15): GRUB notes it in its environment and starts the
    // system as usual; transom-init asks twice on the screen before it
    // removes everything on the data disk (docs/updates.md).
    menu.push_str(
        "menuentry \"Transom: start over (remove everything)\" {\n\
         \x20   set start_over=yes\n\
         \x20   save_env start_over\n\
         \x20   if [ \"$grub_platform\" = efi -a -f /transom/$slot/transom.efi ]; then chainloader /transom/$slot/transom.efi\n\
         \x20   else source /transom/$slot/slot.cfg; fi\n\
         }\n",
    );
    fs::write(out.join("transom/menu.cfg"), menu).ctx(|| "writing menu.cfg".to_string())?;
    let mut list: Vec<(&str, String)> = vec![
        ("vmlinuz", "boot/vmlinuz".into()),
        ("initramfs.img", "boot/initramfs.img".into()),
        ("system.erofs", "transom/system.erofs".into()),
        ("system.verity", "transom/system.verity".into()),
        ("slot.cfg", "transom/slot.cfg".into()),
        ("menu.cfg", "transom/menu.cfg".into()),
    ];
    if memtest {
        list.push(("memtest.efi", "boot/memtest.efi".into()));
        list.push(("memtest.bin", "boot/memtest.bin".into()));
    }
    if out.join("transom/nonfree.erofs").exists() {
        list.push(("nonfree.erofs", "transom/nonfree.erofs".into()));
        list.push(("nonfree.verity", "transom/nonfree.verity".into()));
    }
    for u in s.ucode {
        list.push((u.as_str(), format!("boot/{u}")));
    }
    // The signed kernel images (UEFI) and what goes on the EFI partition:
    // shim, MokManager, GRUB and the Secure Boot certificate.
    for (n, iso) in [
        ("transom.efi", "transom/transom.efi"),
        ("transom-nofree.efi", "transom/transom-nofree.efi"),
        ("transom-basic.efi", "transom/transom-basic.efi"),
        ("shimx64.efi", "transom/esp/shimx64.efi"),
        ("mmx64.efi", "transom/esp/mmx64.efi"),
        ("grubx64.efi", "transom/esp/grubx64.efi"),
        ("transom.cer", "transom/esp/transom.cer"),
    ] {
        if out.join(iso).exists() {
            list.push((n, iso.to_string()));
        }
    }
    let mut files = Vec::new();
    for (n, iso) in list {
        let p = out.join(&iso);
        let size = fs::metadata(&p).ctx(|| format!("reading {}", p.display()))?.len();
        files.push(FileEntry { name: n.to_string(), sha256: sha256_file(&p)?, size, iso_path: iso });
    }
    let m = Manifest { name: name.to_string(), version: version.to_string(), serial, edition: edition.to_string(), files };
    sign_into(paths, &m, &out.join("transom"))
}

fn sign_into(paths: &Paths, m: &Manifest, dir: &Path) -> R<()> {
    let text = m.write();
    fs::write(dir.join("manifest.ini"), &text).ctx(|| "writing manifest.ini".to_string())?;
    let (key, sig) = signing::sign_manifest(paths, DEFAULT_KEY, text.as_bytes(), &format!("the update {} {} (serial {})", m.name, m.version, m.serial))?;
    match sig {
        Some(sig) => {
            fs::write(dir.join("manifest.sig"), format!("{}\n", hex(&sig))).ctx(|| "writing manifest.sig".to_string())?;
            println!("tbuild: manifest signed with {key} (serial {})", m.serial);
        }
        None => println!("tbuild: no signing key {} (tbuild keygen {key}): the manifest is unsigned", key_path(paths, &key).display()),
    }
    Ok(())
}

/// `tbuild update <name> [--serial=N] [--broken]`: the last built ISO of
/// that name as an update folder, out/<name>-update: its files under their
/// slot names, and the manifest signed again (with the serial given).
/// --broken changes the slot's root hash (in slot.cfg for BIOS starts, and
/// in the signed kernel images for UEFI ones, signed again), so the update
/// is signed but can't start (for the rollback tests). --new-loader gives it a GRUB that
/// differs from the image's (one more line in its built-in config, signed
/// again), for the EFI partition test (tests/vm/update-esp.ini); its folder
/// is <name>-update-loader.
pub fn update(paths: &Paths, name: &str, serial: Option<u64>, broken: bool, new_loader: bool) -> R<()> {
    // From the ISO itself, so an update is exactly what was released.
    let iso = paths.work.join("out").join(format!("{name}.iso"));
    let iso = if iso.exists() { iso } else { paths.work.join("out").join(format!("transom-{name}.iso")) };
    let tree = paths.work.join("tmp").join(format!("{name}-iso"));
    if tree.exists() {
        fs::remove_dir_all(&tree).ctx(|| format!("clearing {}", tree.display()))?;
    }
    fs::create_dir_all(&tree).ctx(|| format!("creating {}", tree.display()))?;
    let st = std::process::Command::new("xorriso")
        .args(["-osirrox", "on", "-indev"])
        .arg(&iso)
        .args(["-extract", "/transom"])
        .arg(tree.join("transom"))
        .args(["-extract", "/boot"])
        .arg(tree.join("boot"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ctx(|| "running xorriso".to_string())?;
    if !st.success() {
        return Err(format!("couldn't unpack {} (tools/tb image {name})", iso.display()));
    }
    let text = fs::read_to_string(tree.join("transom/manifest.ini")).ctx(|| format!("{} has no manifest (an older image)", iso.display()))?;
    let mut m = Manifest::parse(&text)?;
    let out = paths.work.join("out").join(format!("{name}-update{}{}", if new_loader { "-loader" } else { "" }, if broken { "-broken" } else { "" }));
    if out.exists() {
        fs::remove_dir_all(&out).ctx(|| format!("clearing {}", out.display()))?;
    }
    fs::create_dir_all(&out).ctx(|| format!("creating {}", out.display()))?;
    for f in &mut m.files {
        let src = tree.join(&f.iso_path);
        let dst = out.join(&f.name);
        if f.name == "slot.cfg" && broken {
            let cfg = fs::read_to_string(&src).ctx(|| "reading slot.cfg".to_string())?;
            // Every entry's root hash (with and without the firmware pack).
            let mut bad = cfg.clone();
            let mut from = 0;
            while let Some(i) = bad[from..].find("transom.roothash=") {
                let at = from + i + "transom.roothash=".len();
                bad.replace_range(at..at + 64, &"0".repeat(64));
                from = at + 64;
            }
            if from == 0 {
                return Err("slot.cfg has no root hash".into());
            }
            fs::write(&dst, &bad).ctx(|| "writing slot.cfg".to_string())?;
            f.sha256 = crate::util::sha256_bytes(bad.as_bytes());
            f.size = bad.len() as u64;
        } else if broken && f.name.starts_with("transom") && f.name.ends_with(".efi") {
            // The signed kernel images (UEFI starts) carry the root hash in
            // their command line: zeroed the same way, and signed again.
            let mut b = fs::read(&src).ctx(|| format!("reading {}", f.name))?;
            let pat = b"transom.roothash=";
            let mut i = 0;
            let mut n = 0;
            while i + pat.len() + 64 <= b.len() {
                // Only a real hash (64 hex digits): the image holds the
                // initramfs, and transom-boot's own code has the bare
                // "transom.roothash=" (to read the command line); zeroing
                // what followed it there broke the program (R14: it
                // segfaulted at start instead of saying it couldn't).
                if &b[i..i + pat.len()] == pat && b[i + pat.len()..i + pat.len() + 64].iter().all(u8::is_ascii_hexdigit) {
                    let at = i + pat.len();
                    b[at..at + 64].fill(b'0');
                    n += 1;
                    i = at + 64;
                } else {
                    i += 1;
                }
            }
            if n == 0 {
                return Err(format!("{} has no root hash", f.name));
            }
            fs::write(&dst, &b).ctx(|| format!("writing {}", f.name))?;
            if let Some(k) = signing::efi_key(paths)? {
                let _ = std::process::Command::new("sbattach").arg("--remove").arg(&dst).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
                k.sign(paths, &dst, &f.name)?;
            }
            f.sha256 = sha256_file(&dst)?;
            f.size = fs::metadata(&dst).ctx(|| format!("sizing {}", f.name))?.len();
        } else if f.name == "grubx64.efi" && new_loader {
            let work = paths.work.join("tmp").join(format!("{name}-loader"));
            fs::create_dir_all(&work).ctx(|| format!("creating {}", work.display()))?;
            let find = format!("search --no-floppy --label {} --set=root\n", transom_config::updates::SYSTEM_LABEL);
            crate::image::signed_grub_with(paths, &work, &dst, &find, "set transom_loader=refreshed\n", signing::efi_key(paths)?.as_ref())?;
            let _ = fs::remove_dir_all(&work);
            f.sha256 = sha256_file(&dst)?;
            f.size = fs::metadata(&dst).ctx(|| "sizing grubx64.efi".to_string())?.len();
        } else {
            fs::rename(&src, &dst).or_else(|_| fs::copy(&src, &dst).map(|_| ())).ctx(|| format!("moving {}", src.display()))?;
        }
    }
    if new_loader && !m.files.iter().any(|f| f.name == "grubx64.efi") {
        return Err("the image has no signed GRUB for --new-loader".into());
    }
    if let Some(s) = serial {
        m.serial = s;
    }
    sign_into(paths, &m, &out)?;
    let _ = fs::remove_dir_all(&tree);
    println!("tbuild: update {} (serial {}{})", out.display(), m.serial, if broken { ", BROKEN on purpose" } else if new_loader { ", with a GRUB of its own" } else { "" });
    Ok(())
}
