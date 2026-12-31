//! Building a Transom system image and live ISO from built packages, following
//! an image definition in image/<name>.ini (see docs/images.md).

use crate::build::{read_manifest, snapshot, snapshot_epoch};
use crate::recipe;
use crate::util::{bail, output, run, sha256_bytes, sha256_file, Ctx, Paths, R};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::Command;
use transom_ini::Document;

pub struct Options {
    /// Places in the system image to corrupt after hashing, as byte offsets
    /// or percentages ("50%"), for tests that check a tampered image is refused.
    pub tamper: Vec<String>,
}

struct Def {
    name: String,
    version: String,
    /// In the manifest, so an update goes only to the same kind of Transom
    /// ("" for the ordinary one).
    edition: String,
    label: String,
    packages: Vec<String>,
    initramfs: String,
    languages: Vec<String>,
    compression: String,
    cmdline: String,
    dirs: Vec<String>,
    links: Vec<(String, String)>,
    /// Packages of the non-free firmware pack (design 4.3), if the image has one.
    nonfree: Vec<String>,
    /// Files left out of the packages ([layout] drop, less keep): path patterns.
    drop: Vec<String>,
    keep: Vec<String>,
}

fn load_def(paths: &Paths, name: &str) -> R<Def> {
    let file = paths.at(Path::new("image").join(format!("{name}.ini")));
    let mut doc = Document::load(&file).map_err(|e| e.to_string())?;
    // base = NAME: this image is image/NAME.ini with these settings over it
    // (add_packages adds to its packages).
    if let Some(base) = doc.section("image").and_then(|s| s.value("base")).map(str::to_string) {
        let mut b = Document::load(&paths.at(Path::new("image").join(format!("{base}.ini")))).map_err(|e| e.to_string())?;
        b.layer(doc);
        doc = b;
    }
    let img = doc.section("image").ok_or_else(|| format!("{}: needs an [image] section", file.display()))?;
    let need = |k: &str| img.require(k).map(|e| e.value.clone()).map_err(|e| e.to_string());
    let list = |s: Option<&transom_ini::Section>, k: &str| s.and_then(|s| s.get(k)).map(|e| e.as_list()).unwrap_or_default();
    let layout = doc.section("layout");
    let mut links = Vec::new();
    for l in list(layout, "links") {
        let Some((from, to)) = l.split_once("->") else { bail!("{}: link '{l}' should look like 'bin -> usr/bin'", file.display()) };
        links.push((from.trim().to_string(), to.trim().to_string()));
    }
    let label = need("label")?;
    if label.len() > 32 || !label.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
        bail!("{}: label must be at most 32 of A-Z, 0-9 and _ (an ISO volume label)", file.display());
    }
    let edition = img.value("edition").unwrap_or("").trim().to_string();
    if !transom_config::updates::valid_edition(&edition) {
        bail!("{}: edition must be lower-case letters, digits and hyphens", file.display());
    }
    Ok(Def {
        name: need("name")?,
        version: need("version")?,
        edition,
        label,
        packages: list(Some(img), "packages").into_iter().chain(list(Some(img), "add_packages")).collect(),
        initramfs: need("initramfs")?,
        languages: list(Some(img), "languages"),
        compression: img.value("compression").unwrap_or("lz4hc").to_string(),
        cmdline: img.value("cmdline").unwrap_or("quiet").to_string(),
        dirs: list(layout, "dirs"),
        links,
        nonfree: list(doc.section("nonfree"), "packages"),
        drop: list(layout, "drop"),
        keep: list(layout, "keep"),
    })
}

pub fn build(paths: &Paths, name: &str, opts: &Options) -> R<()> {
    let def = load_def(paths, name)?;
    let snap = snapshot();
    let epoch = snapshot_epoch(&snap);
    let work = paths.work.join("image").join(&def.name);
    let root = work.join("root");
    if work.exists() {
        fs::remove_dir_all(&work).ctx(|| format!("clearing {}", work.display()))?;
    }
    fs::create_dir_all(&root).ctx(|| "creating image root".to_string())?;

    // Packages and everything they need at run time.
    let mut all = BTreeSet::new();
    for p in &def.packages {
        all.insert(p.clone());
        all.extend(recipe::runtime_closure(paths, &recipe::load(paths, p)?)?);
    }
    // The hardware test disc's SSH and developer key never go into a release
    // image (R15): only an image named for hardware testing may have them.
    if all.contains("transom-hwtest") && !def.name.contains("hwtest") {
        return Err(format!("{}: transom-hwtest (SSH on, the developer's key) is only for the hardware test image, never a release", def.name));
    }
    let mut manifests = BTreeMap::new();
    let mut stale = Vec::new();
    for p in &all {
        let m = read_manifest(paths, p)?.ok_or_else(|| format!("{p} is in the image but not built (tools/tb build {p})"))?;
        // Transom's own packages are built from this repository: one built
        // before its sources last changed would miss the change (a program
        // reading system.ini, say, refusing a setting added since).
        let r = recipe::load(paths, p)?;
        // Its recipe changed since it was built (a new source commit, say):
        // stale too (an image once took Quill's previous build). Compared by
        // the build's own key, not file times.
        if crate::build::out_of_date(paths, p)? {
            stale.push(p.clone());
            manifests.insert(p.clone(), m);
            continue;
        }
        if !r.local.is_empty() {
            let built = fs::metadata(paths.pkgs(p).join("manifest.ini")).and_then(|m| m.modified()).ok();
            let newest = r.local.iter().filter_map(|l| newest_mtime(&paths.at(l))).max();
            if let (Some(b), Some(n)) = (built, newest) {
                if n > b {
                    stale.push(p.clone());
                }
            }
        }
        manifests.insert(p.clone(), m);
    }
    // The initramfs program too.
    if let Ok(r) = recipe::load(paths, &def.initramfs) {
        let built = fs::metadata(paths.pkgs(&def.initramfs).join("manifest.ini")).and_then(|m| m.modified()).ok();
        let newest = r.local.iter().filter_map(|l| newest_mtime(&paths.at(l))).max();
        if let (Some(b), Some(n)) = (built, newest) {
            if n > b {
                stale.push(def.initramfs.clone());
            }
        }
    }
    if !stale.is_empty() {
        bail!("built before their sources last changed: {} (tools/tb build {})", stale.join(", "), stale.join(" "));
    }
    println!("tbuild: image {} {}: {} packages", def.name, def.version, all.len());

    // Layout first, then packages; a file supplied by two packages is an error
    // unless both copies are identical.
    for d in &def.dirs {
        fs::create_dir_all(root.join(d)).ctx(|| format!("creating {d}"))?;
    }
    for (from, to) in &def.links {
        let at = root.join(from);
        fs::create_dir_all(at.parent().unwrap()).ctx(|| format!("creating folder for {from}"))?;
        symlink(to, &at).ctx(|| format!("linking {from}"))?;
    }
    let mut owners: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut listing = String::new();
    for (p, m) in &manifests {
        let kinds: &[&str] = if def.languages.is_empty() { &["runtime"] } else { &["runtime", "lang"] };
        for &kind in kinds {
            let Some(file) = m.value("files", kind) else { continue };
            for line in section_lines(&fs::read_to_string(paths.pkgs(p).join("files.txt")).ctx(|| format!("reading {p} file list"))?, kind) {
                let (path, id) = parse_listing(&line);
                if let Some((other, other_id)) = owners.get(&path) {
                    if *other_id != id {
                        bail!("{p} and {other} both supply {path} (with different contents)");
                    }
                }
                owners.insert(path, (p.clone(), id));
            }
            run(Command::new("tar").args(["--zstd", "-xpf"]).arg(paths.pkgs(p).join(file)).arg("-C").arg(&root).args(["--keep-directory-symlink", "--no-overwrite-dir"]))?;
        }
        listing.push_str(&format!("{p} = {}-{}\n", m.value("package", "version").unwrap_or("?"), m.value("package", "release").unwrap_or("?")));
    }
    if !def.languages.is_empty() {
        println!("tbuild: note: languages = {} (all translations of included packages are added for now)", def.languages.join(", "));
    }

    if !def.drop.is_empty() {
        let any = |pats: &[String], p: &str| pats.iter().any(|g| crate::glob::matches(g, p));
        let (mut n, mut bytes) = (0, 0);
        for f in crate::util::walk(&root)? {
            let p = f.to_string_lossy();
            if any(&def.drop, &p) && !any(&def.keep, &p) {
                let at = root.join(&f);
                bytes += fs::symlink_metadata(&at).map(|m| m.len()).unwrap_or(0);
                fs::remove_file(&at).ctx(|| format!("leaving out {p}"))?;
                n += 1;
            }
        }
        println!("tbuild: left out {n} files ({} MB)", bytes / 1_000_000);
    }

    // Start menu entries (and autostart ones) must start something the image
    // has: CUPS's "Manage Printing" opened a web interface Transom doesn't
    // run, with a program (htmlview) it doesn't have either.
    let dead = dead_launchers(&root);
    if !dead.is_empty() {
        bail!("launchers that start nothing (drop them in their recipe):\n  {}", dead.join("\n  "));
    }

    // The non-free firmware pack's tree (signed kernel modules and all),
    // made now so the library cache below can name its libraries.
    let pack = if def.nonfree.is_empty() { None } else { Some(prepare_nonfree(paths, &def, &work, &all)?) };

    // Caches the system would otherwise build at every start: library paths
    // and module lists. Libraries in the pack (the NVIDIA driver's, in
    // /usr/lib/nonfree/<name>/lib) are in the cache too, so programs find them
    // while the pack is mounted; without it, the loader skips the cache's
    // entries for files that aren't there and searches on as usual.
    match &pack {
        Some(nf) if !nf.lib_dirs.is_empty() => {
            let at = root.join("usr/lib/nonfree");
            run(Command::new("cp").arg("-al").arg(format!("{}/.", nf.tree.display())).arg(&at))?;
            let r = run(Command::new("ldconfig").arg("-r").arg(&root).args(&nf.lib_dirs));
            for e in fs::read_dir(&at).ctx(|| "listing usr/lib/nonfree".to_string())?.flatten() {
                let p = e.path();
                if p.is_dir() && !p.is_symlink() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) }.ctx(|| format!("clearing {}", p.display()))?;
            }
            r?;
            println!("tbuild: library cache includes the pack's {}", nf.lib_dirs.join(", "));
        }
        _ => run(Command::new("ldconfig").arg("-r").arg(&root))?,
    }
    // GLib programs' compiled settings definitions (Arch compiles them in a
    // package hook): the accessibility bus can't start without them.
    let schemas = root.join("usr/share/glib-2.0/schemas");
    if fs::read_dir(&schemas).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().ends_with(".gschema.xml")))) {
        run(Command::new("glib-compile-schemas").arg(&schemas))?;
    }
    let modules = root.join("usr/lib/modules");
    let kver = fs::read_dir(&modules).ctx(|| "the image has no kernel (usr/lib/modules)".to_string())?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).next().ok_or("no kernel version in usr/lib/modules")?;
    run(Command::new("depmod").arg("-b").arg(root.join("usr")).arg(&kver))?;

    // A release (signed with a release update key): the development keys'
    // public halves and certificates leave the image, so it trusts only the
    // release keys and their spares (docs/updates.md). Development builds
    // keep them all, so tests sign with the development keys.
    if release_signed() {
        for (dir, ext) in [("usr/lib/transom/update-keys", "pub"), ("usr/lib/transom/secureboot", "cer")] {
            for name in ["dev", "dev-spare"] {
                let p = root.join(dir).join(format!("{name}.{ext}"));
                if p.exists() {
                    fs::remove_file(&p).ctx(|| format!("removing {}", p.display()))?;
                }
            }
            let left: Vec<String> = fs::read_dir(root.join(dir)).ctx(|| format!("listing {dir}"))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            if left.iter().any(|n| !n.starts_with("release")) || left.is_empty() {
                bail!("a release image's {dir} should hold only the release keys, not {}", left.join(", "));
            }
        }
        println!("tbuild: a release: the development keys' public halves and certificates are left out");
    }
    // Transom's name and version (Settings' About, the sign-in banner, the
    // boot menu's entries through the kernel images), from the image
    // definition; a development build says so. (A file of its own in
    // transom-base said "0.1 (development)" in 1.0's first build.) Written
    // anew, not through a link into the package store.
    let os_release = root.join("etc/os-release");
    if os_release.exists() || os_release.is_symlink() {
        fs::remove_file(&os_release).ctx(|| "removing etc/os-release".to_string())?;
    }
    fs::write(&os_release, os_release_text(&def.version, release_signed())).ctx(|| "writing etc/os-release".to_string())?;

    // A readable record of exactly what is in this image.
    let mut info = format!(
        "; What this Transom image contains. Written by tbuild when the image was built.\n[image]\nname = {}\nversion = {}\nkernel = {kver}\nsnapshot = {snap}\n\n[packages]\n",
        def.name, def.version
    );
    info.push_str(&listing);
    fs::create_dir_all(root.join("usr/lib/transom")).ctx(|| "creating usr/lib/transom".to_string())?;
    fs::write(root.join("usr/lib/transom/image.ini"), info).ctx(|| "writing image.ini".to_string())?;

    // The read-only system image and its dm-verity hash tree.
    let out = work.join("iso");
    fs::create_dir_all(out.join("transom")).ctx(|| "creating ISO tree".to_string())?;
    fs::create_dir_all(out.join("boot/grub")).ctx(|| "creating ISO tree".to_string())?;
    let erofs = out.join("transom/system.erofs");
    let seed = sha256_bytes(format!("{}\0{}\0{listing}", def.name, def.version).as_bytes());
    let (roothash, blocks) = verified_image(&root, &erofs, &out.join("transom/system.verity"), "transom-system", &def.compression, epoch, &seed)?;
    let salt = &seed[32..64];
    let size = blocks * 4096;

    for spot in &opts.tamper {
        let at: u64 = match spot.strip_suffix('%') {
            Some(p) => p.parse::<u64>().map_err(|_| format!("--tamper: bad percentage '{spot}'"))?.min(99) * size / 100,
            None => spot.parse().map_err(|_| format!("--tamper: '{spot}' is not a byte offset or percentage"))?,
        };
        let mut f = fs::OpenOptions::new().read(true).write(true).open(&erofs).ctx(|| "opening image to tamper".to_string())?;
        use std::os::unix::fs::FileExt;
        let mut b = [0u8; 1];
        f.read_exact_at(&mut b, at).ctx(|| format!("reading byte {at}"))?;
        b[0] ^= 0xff;
        f.write_all_at(&b, at).ctx(|| format!("changing byte {at}"))?;
        f.flush().ok();
        println!("tbuild: TAMPERED with byte {at} of the system image after hashing (test image)");
    }

    // Kernel, initramfs, bootloader config.
    fs::copy(modules.join(&kver).join("vmlinuz"), out.join("boot/vmlinuz")).ctx(|| "copying kernel".to_string())?;
    let boot = read_manifest(paths, &def.initramfs)?.ok_or_else(|| format!("{} is not built", def.initramfs))?;
    let boot_root = work.join("initramfs-pkg");
    fs::create_dir_all(&boot_root).ctx(|| "unpacking initramfs package".to_string())?;
    run(Command::new("tar").args(["--zstd", "-xpf"]).arg(paths.pkgs(&def.initramfs).join(boot.value("files", "runtime").unwrap_or(""))).arg("-C").arg(&boot_root))?;
    let program = fs::read(boot_root.join("usr/lib/transom/transom-boot")).ctx(|| format!("{} has no usr/lib/transom/transom-boot", def.initramfs))?;
    write_initramfs(&out.join("boot/initramfs.img"), &program, epoch)?;

    let params = format!(
        "{} transom.label={} transom.roothash={roothash} transom.salt={salt} transom.blocks={blocks}",
        def.cmdline, def.label
    );
    // The non-free firmware pack and the early microcode that comes with it.
    let (nonfree, ucode) = match &pack { None => (String::new(), String::new()), Some(nf) => finish_nonfree(&def, nf, &out, epoch)? };
    let title = format!("Transom {}", def.version);
    // Secure Boot (docs/updates.md): on UEFI PCs each entry starts a signed
    // kernel image (kernel, initramfs and command line in one file, which
    // the firmware's trust covers whole); BIOS PCs load the parts.
    let sb = crate::signing::efi_key(paths)?;
    // The kernel inside is signed too, as ukify does when it signs: the
    // stub asks the firmware to start it.
    let mut inner = out.join("boot/vmlinuz");
    if let Some(key) = &sb {
        let signed = work.join("vmlinuz-signed");
        fs::copy(&inner, &signed).ctx(|| "copying kernel".to_string())?;
        key.sign(paths, &signed, "the kernel")?;
        inner = signed;
    }
    let uki = |file: &str, cmdline: &str, with_ucode: bool| -> R<()> {
        let mut c = Command::new("ukify");
        c.arg("build").arg("--linux").arg(&inner);
        if with_ucode {
            for u in ucode.split_whitespace() {
                c.arg("--initrd").arg(out.join(u.trim_start_matches('/')));
            }
        }
        c.arg("--initrd").arg(out.join("boot/initramfs.img")).arg("--cmdline").arg(cmdline);
        c.arg("--os-release").arg(format!("@{}", root.join("etc/os-release").display())).arg("--uname").arg(&kver);
        c.arg("--stub").arg(UKI_STUB).arg("--output").arg(out.join(file)).env("SOURCE_DATE_EPOCH", epoch.to_string());
        output(&mut c)?;
        match &sb {
            Some(key) => key.sign(paths, &out.join(file), file),
            None => Ok(()),
        }
    };
    let entry = |name: &str, efi: &str, extra: &str, nf: &str, uc: &str| {
        // Basic graphics on a BIOS PC: GRUB sets a VESA mode first, so the
        // kernel has a screen to draw on without the GPU's own driver
        // (UEFI firmware leaves one set up anyway).
        let video = if extra.contains("nomodeset") { "        insmod all_video\n        set gfxpayload=1024x768x32,1024x768,auto\n" } else { "" };
        format!(
            "menuentry \"{name}\" {{\n    if [ \"$grub_platform\" = efi ]; then\n        chainloader /transom/{efi}\n    else\n{video}        linux /boot/vmlinuz {params}{nf}{extra}\n        initrd {uc}/boot/initramfs.img\n    fi\n}}\n"
        )
    };
    uki("transom/live.efi", &format!("{params}{nonfree}"), true)?;
    uki("transom/live-basic.efi", &format!("{params}{nonfree} nomodeset"), true)?;
    let mut grub = format!(
        "# Written by tbuild. The root hashes below are what make the system image\n\
         # and the firmware pack trustworthy: transom-boot refuses an image that\n\
         # doesn't match its hash.\n\
         serial --unit=0 --speed=115200\n\
         terminal_input serial console\n\
         terminal_output serial console\n\
         set timeout=3\n{}{}",
        entry(&title, "live.efi", "", &nonfree, &ucode),
        entry(&format!("{title} (basic graphics)"), "live-basic.efi", " nomodeset", &nonfree, &ucode)
    );
    if !nonfree.is_empty() {
        uki("transom/live-nofree.efi", &params, false)?;
        grub.push_str(&entry(&format!("{title} without manufacturer drivers"), "live-nofree.efi", "", "", ""));
    }
    // A memory test (memtest86+), when the image has it: for PCs that crash
    // for no clear reason. GRUB starts the same program both ways; on UEFI
    // it is signed like the kernel images, for Secure Boot.
    let memtest = root.join("usr/lib/memtest86+");
    if memtest.join("memtest.efi").is_file() && memtest.join("memtest.bin").is_file() {
        fs::copy(memtest.join("memtest.efi"), out.join("boot/memtest.efi")).ctx(|| "copying memtest86+".to_string())?;
        fs::copy(memtest.join("memtest.bin"), out.join("boot/memtest.bin")).ctx(|| "copying memtest86+".to_string())?;
        if let Some(key) = &sb {
            key.sign(paths, &out.join("boot/memtest.efi"), "the memory test")?;
        }
        grub.push_str(
            "menuentry \"Memory test (memtest86+)\" {\n    if [ \"$grub_platform\" = efi ]; then\n        linux /boot/memtest.efi\n    else\n        linux /boot/memtest.bin\n    fi\n}\n",
        );
    }
    fs::write(out.join("boot/grub/grub.cfg"), grub).ctx(|| "writing grub.cfg".to_string())?;
    // An installed system's kernel images: the same with the slot's
    // command line (transom-boot finds its slot by the root hash).
    let slot_params = format!(
        "{} transom.label={} transom.onfail=reboot transom.roothash={roothash} transom.salt={salt} transom.blocks={blocks}",
        def.cmdline,
        transom_config::updates::SYSTEM_LABEL
    );
    uki("transom/transom.efi", &format!("{slot_params}{nonfree}"), true)?;
    uki("transom/transom-basic.efi", &format!("{slot_params}{nonfree} nomodeset"), true)?;
    if !nonfree.is_empty() {
        uki("transom/transom-nofree.efi", &slot_params, false)?;
    }
    // GRUB for UEFI, started by shim: every module built in (Secure Boot
    // allows no loading), signed; the live disc's finds the disc, an
    // installed system's its system partition.
    let shim_dir = root.join("usr/lib/transom/shim");
    let certs = root.join("usr/lib/transom/secureboot");
    let cert = match &sb {
        Some(key) => key.certificate_in(&certs)?,
        None => certs.join("dev.cer"),
    };
    fs::create_dir_all(out.join("transom/esp")).ctx(|| "creating ISO tree".to_string())?;
    signed_grub(paths, &work, &out.join("transom/esp/grubx64.efi"), &format!("search --no-floppy --label {} --set=root\n", transom_config::updates::SYSTEM_LABEL), sb.as_ref())?;
    let live_grub = work.join("grub-live.efi");
    signed_grub(paths, &work, &live_grub, &format!("search --no-floppy --label {} --set=root\n", def.label), sb.as_ref())?;
    for f in ["shimx64.efi", "mmx64.efi"] {
        fs::copy(shim_dir.join(f), out.join("transom/esp").join(f)).ctx(|| format!("copying {f} (is shim-signed in the image?)"))?;
    }
    fs::copy(&cert, out.join("transom/esp/transom.cer")).ctx(|| "copying the Secure Boot certificate".to_string())?;

    // What an installed system's slot holds (roadmap step 14): its boot
    // entry and the signed list of its files. The serial orders updates.
    let ucode_files: Vec<String> = ucode.split_whitespace().filter_map(|u| u.strip_prefix("/boot/")).map(String::from).collect();
    // TRANSOM_SERIAL if given; otherwise the time of the repository's last
    // commit, so each committed build is newer than the one before (the
    // snapshot's date, used until 2026-11-21, was the same for every build,
    // so an installed system refused every later build as not newer).
    let serial = std::env::var("TRANSOM_SERIAL").ok().and_then(|s| s.parse().ok()).or_else(|| [Some(&paths.repo), paths.extra.as_ref()].into_iter().flatten().filter_map(|r| last_commit_time(r)).max()).unwrap_or(epoch).max(epoch);
    crate::updates::write_slot(
        paths,
        &out,
        &def.name,
        &def.version,
        &def.edition,
        serial,
        &crate::updates::Slot { cmdline: &def.cmdline, roothash: &roothash, salt, blocks, nonfree: &nonfree, ucode: &ucode_files },
    )?;
    // Signed with a key the image itself doesn't trust, it could neither be
    // installed from nor updated to the next one.
    let trusted = root.join("usr/lib/transom/update-keys");
    if let (true, Ok(sig)) = (trusted.is_dir(), fs::read_to_string(out.join("transom/manifest.sig"))) {
        let text = fs::read(out.join("transom/manifest.ini")).ctx(|| "reading manifest.ini".to_string())?;
        transom_config::updates::verify(&text, &sig, &trusted).map_err(|_| "the manifest's key isn't among the image's own (in recipes/transom-init, usr/lib/transom/update-keys)")?;
    }

    // One hybrid ISO for BIOS and UEFI, from DVD or USB stick.
    let suffix: String = opts.tamper.iter().map(|t| format!("-tampered-{}", t.replace('%', "pct"))).collect();
    let iso = paths.work.join("out").join(format!("{}{suffix}.iso", def.name));
    fs::create_dir_all(iso.parent().unwrap()).ctx(|| "creating out folder".to_string())?;
    let _ = fs::remove_file(&iso);
    // grub-mkrescue ignores SOURCE_DATE_EPOCH: it names the ISO's marker file
    // (/.disk/<time>.uuid, embedded in GRUB's search config) and the EFI boot
    // image's serial number after the clock. Freezing the clock at the
    // snapshot's midnight (libfaketime) makes the whole ISO reproducible.
    let frozen = if epoch == 0 { "1970-01-01 00:00:00".to_string() } else { format!("{} 00:00:00", snap.replace('/', "-")) };
    let mut mk = Command::new("grub-mkrescue");
    mk.env("SOURCE_DATE_EPOCH", epoch.to_string())
        .env("LD_PRELOAD", "/usr/lib/faketime/libfaketime.so.1")
        .env("FAKETIME", frozen)
        .env("TZ", "UTC")
        .arg("-o")
        .arg(&iso)
        .arg(&out)
        .args(["--", "-volid", &def.label]);
    let res = mk.output().ctx(|| "running grub-mkrescue".to_string())?;
    if !res.status.success() {
        bail!("grub-mkrescue failed:\n{}", String::from_utf8_lossy(&res.stderr));
    }
    // Its UEFI start becomes shim, then our signed GRUB (Secure Boot): the
    // EFI boot image is replaced, the rest of the disc kept as it is.
    let efi_img = work.join("efi.img");
    let _ = fs::remove_file(&efi_img);
    run(Command::new("mkfs.fat").args(["-C", "--invariant", "-i", "7EA50001", "-n", "TRANSOM_EFI"]).arg(&efi_img).arg("16384"))?;
    let esp = out.join("transom/esp");
    let frozen_fat = if epoch == 0 { "1970-01-01 00:00:00".to_string() } else { format!("{} 00:00:00", snap.replace('/', "-")) };
    let mt = |c: &mut Command| -> R<()> { run(c.env("MTOOLS_SKIP_CHECK", "1").env("SOURCE_DATE_EPOCH", epoch.to_string()).env("LD_PRELOAD", "/usr/lib/faketime/libfaketime.so.1").env("FAKETIME", &frozen_fat).env("TZ", "UTC")) };
    mt(Command::new("mmd").arg("-i").arg(&efi_img).args(["::/EFI", "::/EFI/BOOT"]))?;
    for (from, to) in [(esp.join("shimx64.efi"), "::/EFI/BOOT/BOOTX64.EFI"), (live_grub.clone(), "::/EFI/BOOT/grubx64.efi"), (esp.join("mmx64.efi"), "::/EFI/BOOT/mmx64.efi"), (esp.join("transom.cer"), "::/ENROLL_THIS_KEY_IN_MOKMANAGER.cer")] {
        mt(Command::new("mcopy").arg("-i").arg(&efi_img).arg(&from).arg(to))?;
    }
    // grub-mkrescue made the BIOS start (GRUB's El Torito image, its
    // modules, the marker its search looks for): those are taken from its
    // ISO, and the disc is written again with xorriso around our EFI image
    // (no Mac HFS+ start: Transom doesn't run on Macs).
    let raw = iso.with_extension("rescue.iso");
    fs::rename(&iso, &raw).ctx(|| "renaming the ISO".to_string())?;
    for d in ["boot/grub/i386-pc", "boot/grub/fonts", ".disk"] {
        let _ = fs::remove_dir_all(out.join(d));
    }
    run(Command::new("xorriso").args(["-osirrox", "on", "-indev"]).arg(&raw).args(["-extract", "/boot/grub/i386-pc"]).arg(out.join("boot/grub/i386-pc")).args(["-extract", "/.disk"]).arg(out.join(".disk")))?;
    fs::copy(&efi_img, out.join("efi.img")).ctx(|| "copying the EFI image".to_string())?;
    fs::create_dir_all(out.join("efi/boot")).ctx(|| "creating efi/boot".to_string())?;
    fs::copy(esp.join("shimx64.efi"), out.join("efi/boot/bootx64.efi")).ctx(|| "copying shim".to_string())?;
    fs::copy(&live_grub, out.join("efi/boot/grubx64.efi")).ctx(|| "copying GRUB".to_string())?;
    fs::copy(esp.join("mmx64.efi"), out.join("efi/boot/mmx64.efi")).ctx(|| "copying MokManager".to_string())?;
    fs::copy(esp.join("transom.cer"), out.join("ENROLL_THIS_KEY_IN_MOKMANAGER.cer")).ctx(|| "copying the certificate".to_string())?;
    let mut x = Command::new("xorriso");
    x.env("SOURCE_DATE_EPOCH", epoch.to_string()).env("LD_PRELOAD", "/usr/lib/faketime/libfaketime.so.1").env("FAKETIME", &frozen_fat).env("TZ", "UTC");
    x.args(["-as", "mkisofs", "-V", &def.label, "-r", "--grub2-mbr", "/usr/lib/grub/i386-pc/boot_hybrid.img", "--protective-msdos-label", "--mbr-force-bootable", "-efi-boot-part", "--efi-boot-image"]);
    x.args(["-c", "/boot.catalog", "-b", "/boot/grub/i386-pc/eltorito.img", "-no-emul-boot", "-boot-load-size", "4", "-boot-info-table", "--grub2-boot-info"]);
    x.args(["-eltorito-alt-boot", "-e", "/efi.img", "-no-emul-boot", "-o"]).arg(&iso).arg(&out);
    let res = x.output().ctx(|| "running xorriso".to_string())?;
    if !res.status.success() {
        bail!("xorriso failed:\n{}", String::from_utf8_lossy(&res.stderr));
    }
    let _ = fs::remove_file(&raw);
    if sb.is_none() {
        println!("tbuild: no Secure Boot key (tbuild keygen secureboot-dev): GRUB and the kernel images are unsigned");
    }
    let iso_size = fs::metadata(&iso).ctx(|| "sizing ISO".to_string())?.len();
    println!(
        "tbuild: {} ({} MB): system image {} MB, root hash {roothash}\n         sha256 {}",
        iso.display(),
        iso_size >> 20,
        size >> 20,
        sha256_file(&iso)?
    );
    Ok(())
}

/// systemd's EFI stub (from the build environment's systemd): what turns a
/// kernel, initramfs and command line into one signable EFI program.
pub(crate) const UKI_STUB: &str = "/usr/lib/systemd/boot/efi/linuxx64.efi.stub";

/// Every GRUB module the UEFI GRUB needs, built in.
const GRUB_EFI_MODULES: &str = "part_gpt part_msdos fat iso9660 ext2 normal boot chain linux configfile search search_fs_file search_fs_uuid search_label echo serial terminal test true loadenv sleep regexp efi_gop all_video video_bochs video_cirrus gfxterm font cat ls minicmd halt reboot";

/// A GRUB for UEFI with every module built in, its first lines finding
/// the files (`find`), then reading /boot/grub/grub.cfg there; signed for
/// Secure Boot when there is a key. SBAT says which GRUB it is, for shim.
pub(crate) fn signed_grub(paths: &Paths, work: &Path, to: &Path, find: &str, key: Option<&crate::signing::EfiKey>) -> R<()> {
    signed_grub_with(paths, work, to, find, "", key)
}

/// The same, with `extra` lines in its built-in config (`tbuild update
/// --new-loader`: a GRUB that differs, for the EFI partition test).
pub(crate) fn signed_grub_with(paths: &Paths, work: &Path, to: &Path, find: &str, extra: &str, key: Option<&crate::signing::EfiKey>) -> R<()> {
    let cfg = work.join("grub-embedded.cfg");
    fs::write(&cfg, format!("{find}{extra}set prefix=($root)/boot/grub\nconfigfile ($root)/boot/grub/grub.cfg\n")).ctx(|| "writing GRUB's built-in config".to_string())?;
    let sbat = work.join("grub-sbat.csv");
    // grub,6: the generation this GRUB (2.16) was built as; shim refuses
    // generations it has revoked.
    fs::write(&sbat, "sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\ngrub,6,Free Software Foundation,grub,2.16,https://www.gnu.org/software/grub/\ngrub.transom,1,Transom,grub,2.16,https://www.gnu.org/software/grub/\n").ctx(|| "writing SBAT".to_string())?;
    run(Command::new("grub-mkimage").args(["-O", "x86_64-efi", "-p", "/boot/grub", "-c"]).arg(&cfg).arg("--sbat").arg(&sbat).arg("-o").arg(to).args(GRUB_EFI_MODULES.split(' ')))?;
    match key {
        Some(key) => key.sign(paths, to, &format!("GRUB ({})", to.file_name().unwrap_or_default().to_string_lossy())),
        None => Ok(()),
    }
}

/// Makes an EROFS image of `root` and its dm-verity hash tree, named from
/// `seed` (a sha256 hex string: the first half gives the UUID, the second the
/// salt). Returns the root hash and the image's size in 4 KiB blocks.
fn verified_image(root: &Path, erofs: &Path, verity: &Path, label: &str, compression: &str, epoch: u64, seed: &str) -> R<(String, u64)> {
    let uuid = format!("{}-{}-{}-{}-{}", &seed[0..8], &seed[8..12], &seed[12..16], &seed[16..20], &seed[20..32]);
    run(Command::new("mkfs.erofs")
        .arg(format!("-z{compression}"))
        .arg(format!("-T{epoch}"))
        .args(["--ignore-mtime", "--all-root", "-U"])
        .arg(&uuid)
        .args(["-L", label, "--quiet"])
        .arg(erofs)
        .arg(root))?;
    let size = fs::metadata(erofs).ctx(|| format!("sizing {}", erofs.display()))?.len();
    if size % 4096 != 0 {
        bail!("{} is {size} bytes, not a whole number of 4 KiB blocks", erofs.display());
    }
    let text = output(Command::new("veritysetup")
        .args(["format", "--no-superblock", "--hash=sha256", "--data-block-size=4096", "--hash-block-size=4096"])
        .arg(format!("--salt={}", &seed[32..64]))
        .arg(erofs)
        .arg(verity))?;
    let roothash = text.lines().find_map(|l| l.strip_prefix("Root hash:")).map(|h| h.trim().to_string()).ok_or("veritysetup printed no root hash")?;
    Ok((roothash, size / 4096))
}

/// The non-free firmware pack's tree, before it becomes an image.
struct Nonfree {
    tree: std::path::PathBuf,
    manifest: String,
    /// Early microcode images (name, file), loaded before the kernel.
    ucode: Vec<(String, std::path::PathBuf)>,
    /// Folders of shared libraries in it, as the system sees them
    /// (/usr/lib/nonfree/nvidia/lib).
    lib_dirs: Vec<String>,
}

/// Where transom-boot mounts the pack in the system.
const NONFREE_AT: &str = "/usr/lib/nonfree";

/// Makes the non-free firmware pack's tree (design 4.3): mounted by
/// transom-boot at /usr/lib/nonfree unless the boot menu's "without non-free
/// firmware" entry is chosen. Inside: firmware/ (searched by the kernel),
/// licenses/, pack.ini (the manifest of what it holds), and drivers'
/// folders (a package's usr/lib/nonfree/<name>: the NVIDIA driver's
/// kernel modules, signed here with Transom's module key, and libraries).
/// A pack package may need other packages at run time only if the system
/// image has them (`all`).
fn prepare_nonfree(paths: &Paths, def: &Def, work: &Path, all: &BTreeSet<String>) -> R<Nonfree> {
    let unpack = work.join("nonfree-pkgs");
    let pack = work.join("nonfree");
    fs::create_dir_all(&unpack).ctx(|| "creating firmware pack tree".to_string())?;
    let mut manifest = format!(
        "; The manufacturer drivers and firmware of {} {} (the non-free pack):\n\
         ; firmware and drivers whose source isn't open, free of charge. Written by tbuild. Licences are in licenses/<package>.\n\
         [pack]\nversion = {}\n",
        def.name, def.version, def.version
    );
    for p in &def.nonfree {
        let r = recipe::load(paths, p)?;
        let missing: Vec<String> = recipe::runtime_closure(paths, &r)?.into_iter().filter(|d| !all.contains(d)).collect();
        if !missing.is_empty() {
            bail!("{p} is in the firmware pack and needs {} at run time, which the system image doesn't have", missing.join(", "));
        }
        let m = read_manifest(paths, p)?.ok_or_else(|| format!("{p} is in the firmware pack but not built (tools/tb build {p})"))?;
        run(Command::new("tar").args(["--zstd", "-xpf"]).arg(paths.pkgs(p).join(m.value("files", "runtime").unwrap_or(""))).arg("-C").arg(&unpack))?;
        manifest.push_str(&format!(
            "\n[package.{p}]\nversion = {}-{}\nsummary = {}\nlicence = {}\n",
            m.value("package", "version").unwrap_or("?"),
            m.value("package", "release").unwrap_or("?"),
            r.summary,
            r.licence
        ));
    }
    // Early microcode images go next to the kernel.
    let mut ucode = Vec::new();
    let boot = unpack.join("usr/lib/transom/boot");
    if boot.is_dir() {
        let mut imgs: Vec<_> = fs::read_dir(&boot).ctx(|| "listing microcode".to_string())?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        imgs.sort();
        let kept = work.join("nonfree-ucode");
        fs::create_dir_all(&kept).ctx(|| "keeping microcode".to_string())?;
        for i in imgs {
            fs::rename(boot.join(&i), kept.join(&i)).ctx(|| format!("keeping {i}"))?;
            ucode.push((i.clone(), kept.join(&i)));
        }
        fs::remove_dir_all(&boot).ctx(|| "clearing microcode".to_string())?;
    }
    fs::create_dir_all(&pack).ctx(|| "creating firmware pack".to_string())?;
    for (from, to) in [("usr/lib/firmware", "firmware"), ("usr/share/licenses", "licenses")] {
        if unpack.join(from).exists() {
            fs::rename(unpack.join(from), pack.join(to)).ctx(|| format!("moving {from}"))?;
        }
    }
    // Drivers' own folders: usr/lib/nonfree/<name> is <name> in the pack, so
    // the paths in a package are the paths in the running system.
    let own = unpack.join("usr/lib/nonfree");
    let mut lib_dirs = Vec::new();
    if own.is_dir() {
        let mut names: Vec<String> = fs::read_dir(&own).ctx(|| "listing usr/lib/nonfree".to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for n in names {
            if ["firmware", "licenses", "pack.ini"].contains(&n.as_str()) {
                bail!("usr/lib/nonfree/{n} is the pack's own; a package can't install it");
            }
            fs::rename(own.join(&n), pack.join(&n)).ctx(|| format!("moving usr/lib/nonfree/{n}"))?;
            if pack.join(&n).join("lib").is_dir() {
                lib_dirs.push(format!("{NONFREE_AT}/{n}/lib"));
            }
        }
    }
    let left = output(Command::new("find").arg(&unpack).args(["-mindepth", "1", "-not", "-type", "d"]))?;
    if let Some(f) = left.lines().next() {
        bail!("the firmware pack can only hold usr/lib/firmware, usr/share/licenses, usr/lib/transom/boot and usr/lib/nonfree, not {f}");
    }
    sign_modules(paths, &pack)?;
    fs::write(pack.join("pack.ini"), &manifest).ctx(|| "writing pack.ini".to_string())?;
    Ok(Nonfree { tree: pack, manifest, ucode, lib_dirs })
}

/// The pack's verified image on the disc (transom/nonfree.erofs) and its
/// microcode next to the kernel. Returns the kernel parameters and the
/// microcode part of the initrd line.
fn finish_nonfree(def: &Def, nf: &Nonfree, out: &Path, epoch: u64) -> R<(String, String)> {
    let mut ucode = String::new();
    for (name, file) in &nf.ucode {
        fs::copy(file, out.join("boot").join(name)).ctx(|| format!("copying {name}"))?;
        ucode.push_str(&format!("/boot/{name} "));
    }
    let seed = sha256_bytes(format!("{}\0{}\0nonfree\0{}", def.name, def.version, nf.manifest).as_bytes());
    let (hash, blocks) = verified_image(&nf.tree, &out.join("transom/nonfree.erofs"), &out.join("transom/nonfree.verity"), "transom-nonfree", &def.compression, epoch, &seed)?;
    println!("tbuild: manufacturer drivers and firmware (non-free pack): {} packages, {} MB", def.nonfree.len(), (blocks * 4096) >> 20);
    Ok((format!(" transom.nonfree.roothash={hash} transom.nonfree.salt={} transom.nonfree.blocks={blocks}", &seed[32..64]), ucode))
}

/// The certificate the kernel trusts for modules (recipes/linux).
const MODULE_CERT: &str = "recipes/linux/transom-module-cert.pem";

/// The private key that goes with the kernel's module certificate, in
/// /work/secrets (never in the repository): `<name>.key` with the name from
/// TRANSOM_MODULE_KEY, which must match the certificate; otherwise
/// module-dev.key, or else whichever key file there (`*.key`, `*.pem`)
/// matches it, so the key kept beside the others is found by what it is.
pub fn module_key(paths: &Paths) -> R<Option<std::path::PathBuf>> {
    let secrets = paths.work.join("secrets");
    let wanted = output(Command::new("openssl").args(["x509", "-noout", "-pubkey", "-in"]).arg(paths.repo.join(MODULE_CERT)))?;
    let matches = |key: &Path| {
        Command::new("openssl").args(["pkey", "-pubout", "-passin", "pass:", "-in"]).arg(key).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == wanted.trim())
    };
    if let Ok(name) = std::env::var("TRANSOM_MODULE_KEY") {
        let key = secrets.join(format!("{name}.key"));
        if !key.exists() {
            bail!("TRANSOM_MODULE_KEY={name}: {} isn't there", key.display());
        }
        if !matches(&key) {
            bail!("{} doesn't match the kernel's module certificate ({MODULE_CERT})", key.display());
        }
        return Ok(Some(key));
    }
    let mut candidates = vec![secrets.join("module-dev.key")];
    let mut others: Vec<std::path::PathBuf> = fs::read_dir(&secrets)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "key" || e == "pem")).collect())
        .unwrap_or_default();
    others.sort();
    candidates.extend(others);
    Ok(candidates.into_iter().find(|k| k.is_file() && matches(k)))
}

/// Signs every kernel module (*.ko) in the pack for the kernel's module
/// check, as the kernel's own sign-file does (a detached CMS signature with
/// no signed attributes, then the module_signature trailer), with Transom's
/// module key. ECDSA nonces are derived from the key and the module (RFC
/// 6979), so the same module signs the same way every build and the pack
/// stays reproducible. Without the key the modules stay unsigned (they still
/// load: the kernel's lockdown is off, docs/hardening.md) and this says so.
fn sign_modules(paths: &Paths, pack: &Path) -> R<()> {
    let mut modules: Vec<std::path::PathBuf> = crate::util::walk(pack)?.into_iter().filter(|p| p.extension().is_some_and(|e| e == "ko")).map(|p| pack.join(p)).collect();
    if modules.is_empty() {
        return Ok(());
    }
    modules.sort();
    let Some(key) = module_key(paths)? else {
        println!("tbuild: no module signing key in /work/secrets matches {MODULE_CERT}: the pack's {} kernel modules are unsigned", modules.len());
        return Ok(());
    };
    let cert = paths.repo.join(MODULE_CERT);
    for m in &modules {
        sign_module(m, &key, &cert)?;
    }
    println!("tbuild: signed the pack's {} kernel modules with the module key ({})", modules.len(), key.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    Ok(())
}

/// The trailer a signed module ends with (the kernel's module_signature).
const MODULE_SIG_MAGIC: &[u8] = b"~Module signature appended~\n";

fn sign_module(module: &Path, key: &Path, cert: &Path) -> R<()> {
    let mut data = fs::read(module).ctx(|| format!("reading {}", module.display()))?;
    if data.ends_with(MODULE_SIG_MAGIC) {
        bail!("{} is signed already", module.display());
    }
    let sig = module.with_extension("ko.p7s");
    run(Command::new("openssl")
        .args(["cms", "-sign", "-binary", "-noattr", "-nosmimecap", "-nocerts", "-md", "sha512", "-outform", "DER", "-in"])
        .arg(module)
        .arg("-signer")
        .arg(cert)
        .arg("-inkey")
        .arg(key)
        .args(["-keyopt", "nonce-type:1", "-out"])
        .arg(&sig))?;
    let cms = fs::read(&sig).ctx(|| "reading the signature".to_string())?;
    fs::remove_file(&sig).ctx(|| "removing the signature file".to_string())?;
    data.extend_from_slice(&cms);
    // struct module_signature: algo, hash, id_type (2: PKCS#7), signer_len,
    // key_id_len, 3 bytes of padding, then the signature's length, big-endian.
    data.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0]);
    data.extend_from_slice(&(cms.len() as u32).to_be_bytes());
    data.extend_from_slice(MODULE_SIG_MAGIC);
    fs::write(module, data).ctx(|| format!("writing {}", module.display()))
}

/// Lines of one [kind] section of a package's files.txt.
fn section_lines(text: &str, kind: &str) -> Vec<String> {
    let mut on = false;
    let mut v = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            on = name == kind;
        } else if on && !line.is_empty() {
            v.push(line.to_string());
        }
    }
    v
}

/// (path, identity) from a files.txt line: "<sha> <mode> <size> <path>" or "link <path> -> <target>".
fn parse_listing(line: &str) -> (String, String) {
    if let Some(rest) = line.strip_prefix("link ") {
        let (p, t) = rest.split_once(" -> ").unwrap_or((rest, ""));
        return (p.to_string(), format!("link:{t}"));
    }
    let mut parts = line.splitn(4, ' ');
    let (sha, mode, _size, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next(), parts.next().unwrap_or(""));
    (path.to_string(), format!("{sha}:{mode}"))
}

/// Exec lines Transom never runs, whatever the program: CUPS's web
/// interface (off: WebInterface No) and Wine outside a bottle (Windows
/// programs start through transom-bottle, design 5.1).
const NEVER_RUN: [(&str, &str); 3] = [("localhost:631", "CUPS's web interface, which is off"), ("127.0.0.1:631", "CUPS's web interface, which is off"), ("wine ", "Wine outside a bottle (programs start through transom-bottle)")];

/// The desktop entries in an image root whose program isn't in the image,
/// or which open something Transom doesn't run: "file: why" for each.
pub fn dead_launchers(root: &Path) -> Vec<String> {
    let mut dead = Vec::new();
    for dir in ["usr/share/applications", "etc/xdg/autostart"] {
        let Ok(rd) = fs::read_dir(root.join(dir)) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "desktop")).collect();
        files.sort();
        for f in files {
            let Ok(text) = fs::read_to_string(&f) else { continue };
            let shown = f.strip_prefix(root).unwrap_or(&f).display().to_string();
            if let Some(why) = launcher_problem(root, &text) {
                dead.push(format!("{shown}: {why}"));
            }
        }
    }
    dead
}

/// Why a desktop entry starts nothing (None if it is fine). Only
/// applications are checked; TryExec, when given, must exist too.
fn launcher_problem(root: &Path, text: &str) -> Option<String> {
    let mut in_entry = false;
    let mut kv: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if let (true, Some((k, v))) = (in_entry, l.split_once('=')) {
            kv.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
        }
    }
    if kv.get("Type").map(String::as_str) != Some("Application") {
        return None;
    }
    let exec = kv.get("Exec").map(String::as_str).unwrap_or("");
    for (what, why) in NEVER_RUN {
        if format!("{exec} ").contains(what) {
            return Some(format!("Exec={exec}: {why}"));
        }
    }
    // The program: the first word (quotes and `env NAME=value` allowed).
    let mut words = exec.split_whitespace().map(|w| w.trim_matches('"'));
    let mut prog = words.next().unwrap_or("");
    if prog == "env" || prog == "/usr/bin/env" {
        prog = words.find(|w| !w.contains('=') && !w.starts_with('-')).unwrap_or("");
    }
    for (key, p) in [("Exec", prog), ("TryExec", kv.get("TryExec").map(String::as_str).unwrap_or(""))] {
        if key == "TryExec" && p.is_empty() {
            continue;
        }
        if p.is_empty() {
            return Some("no Exec line".into());
        }
        if !program_in(root, p) {
            return Some(format!("{key}={p}: no such program in the image"));
        }
    }
    None
}

/// Whether a program (a name on PATH, or a full path) is in the image root
/// as an executable file, following links inside the root.
fn program_in(root: &Path, prog: &str) -> bool {
    let start = if prog.starts_with('/') { prog.to_string() } else { format!("/usr/bin/{prog}") };
    let mut path = std::path::PathBuf::from(start);
    for _ in 0..16 {
        let at = root.join(path.strip_prefix("/").unwrap_or(&path));
        let Ok(meta) = fs::symlink_metadata(&at) else { return false };
        if meta.file_type().is_symlink() {
            let Ok(t) = fs::read_link(&at) else { return false };
            path = if t.is_absolute() { t } else { path.parent().unwrap_or(Path::new("/")).join(t) };
            // Tidy "a/../b" so the next round stays inside the root.
            let mut tidy = std::path::PathBuf::from("/");
            for c in path.components() {
                match c {
                    std::path::Component::ParentDir => {
                        tidy.pop();
                    }
                    std::path::Component::Normal(n) => tidy.push(n),
                    _ => {}
                }
            }
            path = tidy;
            continue;
        }
        return meta.is_file() && meta.permissions().mode() & 0o111 != 0;
    }
    false
}

/// Writes an uncompressed "newc" cpio archive holding transom-boot as /init,
/// the folders it mounts on, and /dev/console (so the kernel has somewhere to
/// send its messages before devtmpfs is mounted). Written directly, so no root
/// rights are needed to make the device node.
fn write_initramfs(to: &Path, program: &[u8], epoch: u64) -> R<()> {
    let mut buf = Vec::new();
    let mut ino = 1u32;
    let mut entry = |buf: &mut Vec<u8>, name: &str, mode: u32, data: &[u8], rdev: (u32, u32)| {
        let header = format!(
            "070701{ino:08X}{mode:08X}{:08X}{:08X}{:08X}{epoch:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}",
            0,
            0,
            1,
            data.len(),
            0,
            0,
            rdev.0,
            rdev.1,
            name.len() + 1,
            0
        );
        ino += 1;
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(name.as_bytes());
        buf.push(0);
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        buf.extend_from_slice(data);
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
    };
    for d in ["dev", "proc", "sys", "run"] {
        entry(&mut buf, d, 0o040755, &[], (0, 0));
    }
    entry(&mut buf, "dev/console", 0o020600, &[], (5, 1));
    entry(&mut buf, "init", 0o100755, program, (0, 0));
    entry(&mut buf, "TRAILER!!!", 0, &[], (0, 0));
    let mut f = fs::File::create(to).ctx(|| format!("writing {}", to.display()))?;
    f.write_all(&buf).ctx(|| "writing initramfs".to_string())?;
    fs::set_permissions(to, fs::Permissions::from_mode(0o644)).ctx(|| "setting initramfs permissions".to_string())?;
    Ok(())
}

/// Every package an image ships, as `build` resolves them: its packages
/// (with its base image's) and what they need at run time, the initramfs
/// program, and the non-free firmware pack's packages.
pub struct Shipped {
    pub name: String,
    pub version: String,
    pub packages: BTreeSet<String>,
}

pub fn shipped(paths: &Paths, name: &str) -> R<Shipped> {
    let def = load_def(paths, name)?;
    let mut packages = BTreeSet::new();
    for p in def.packages.iter().chain(std::iter::once(&def.initramfs)).chain(&def.nonfree) {
        packages.insert(p.clone());
        packages.extend(recipe::runtime_closure(paths, &recipe::load(paths, p)?)?);
    }
    Ok(Shipped { name: def.name, version: def.version, packages })
}

/// `tbuild licences <image>`: docs/licences.md, every package in the image
/// (with what it needs at run time) and its licence, from the recipes
/// (roadmap step 18). Also what the roles download when asked for.
pub fn licences(paths: &Paths, name: &str) -> R<String> {
    let def = load_def(paths, name)?;
    let mut all = BTreeSet::new();
    for p in &def.packages {
        all.insert(p.clone());
        all.extend(recipe::runtime_closure(paths, &recipe::load(paths, p)?)?);
    }
    for p in &def.nonfree {
        all.insert(p.clone());
    }
    let mut s = format!(
        "# Licences\n\nEvery package in the Transom image (`image/{name}.ini`, with everything it\nneeds at run time), its version and licence, from its recipe. Transom's own\ncode is GPL-3.0-or-later. Written by\n`tools/tb exec /work/target/release/tbuild licences {name} > docs/licences.md`;\ndon't edit it by hand. Each package's licence text is in\n`/usr/share/licenses/<package>/` on the system.\n\n| Package | Version | Licence | What it is |\n|---|---|---|---|\n"
    );
    let mut lic: BTreeMap<String, usize> = BTreeMap::new();
    for p in &all {
        let r = recipe::load(paths, p)?;
        let nonfree = if def.nonfree.contains(p) { " (manufacturer drivers and firmware)" } else { "" };
        let l = if r.licence.is_empty() { "see the package".to_string() } else { r.licence.clone() };
        *lic.entry(l.clone()).or_default() += 1;
        let name = if r.homepage.is_empty() || r.homepage.contains("example.invalid") { r.name.clone() } else { format!("[{}]({})", r.name, r.homepage) };
        s.push_str(&format!("| {name} | {} | {l} | {}{nonfree} |\n", r.version, r.summary.replace('|', "/")));
    }
    s.push_str(&format!("\n{} packages. Licences used: {}.\n", all.len(), lic.iter().map(|(l, n)| format!("{l} ({n})")).collect::<Vec<_>>().join(", ")));
    s.push_str("\n## From the build environment, in every image\n\n| What | Licence | Where from |\n|---|---|---|\n| GRUB 2.16 for UEFI (the signed GRUB on the EFI partition and the disc) | GPL-3.0-or-later | Arch Linux's grub package in the build container (`grub-mkimage`) |\n| systemd-stub 262 (inside each signed kernel image, `*.efi`) | LGPL-2.1-or-later | Arch Linux's systemd package in the build container |\n");
    s.push_str("\n## Downloaded when asked for, not part of the image\n\n| What | Licence | Where from |\n|---|---|---|\n| Jellyfin 12.4 (the Media role) | GPL-2.0-only | jellyfin.org, its own Linux build with its .NET (MIT) |\n| jellyfin-ffmpeg 7.1.4 | GPL-3.0-or-later | jellyfin.org |\n| Flatpak apps | each app's own | the repositories you install from (Flathub) |\n| The Freelancer remake's server | MIT (Librelancer) and the user's own game data | made from the user's own copy, never distributed |\n| StepHub (the StepHub role) | proprietary, licensed per customer | its own Linux package (the Step family), installed when asked for |\n| Phishing Army's list of phishing sites (R12) | Phishing Army imposes no added restriction on its feeds (its upstream providers keep their rights) | phishing.army, by the list service, for Jalousie's warnings (docs/security.md) |\n| HaGeZi's Threat Intelligence Feeds, medium (R12) | GPL-3.0 | github.com/hagezi/dns-blocklists (through jsDelivr), by the list service |\n| URLhaus and MalwareBazaar's exports (R12, only with an administrator's abuse.ch key) | abuse.ch terms of use: authenticated users, not-for-profit use | abuse.ch, by the list service |\n");
    s.push_str("\n## Data in the image\n\n| What | Licence | Where from |\n|---|---|---|\n| The emoji panel's list of emoji and their names (`src/transom-desktop/src/shell/emoji.txt`, R15), built into the desktop program | Unicode License v3 (© Unicode, Inc.) | Unicode's `emoji-test.txt`, version 16.0 (unicode.org/Public/emoji/16.0) |\n| The code-signing and time-stamping roots of Microsoft's Trusted Root Program (`/usr/lib/transom/codesign`, R12) | CDLA-Permissive-2.0 (the Common CA Database's data; attribution: Common CA Database (CCADB)); root certificates are public data | the CCADB report of Microsoft's program, plus Microsoft's product roots 2010 and 2011 from microsoft.com/pki (`tools/update-codesign-roots.py`) |\n");
    Ok(s)
}

/// The newest modification time of a file or of anything in a folder
/// (build output folders left out).
fn newest_mtime(p: &Path) -> Option<std::time::SystemTime> {
    let meta = fs::symlink_metadata(p).ok()?;
    if meta.is_dir() {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name == "target" || name == ".git" {
            return None;
        }
        fs::read_dir(p).ok()?.flatten().filter_map(|e| newest_mtime(&e.path())).max()
    } else {
        meta.modified().ok()
    }
}

/// Whether this build is a release: its update key (TRANSOM_UPDATE_KEY) is
/// the release key or its spare.
fn release_signed() -> bool {
    std::env::var("TRANSOM_UPDATE_KEY").is_ok_and(|k| k == "update-release" || k == "update-release-spare")
}

/// `/etc/os-release` for an image of this version.
fn os_release_text(version: &str, release: bool) -> String {
    let shown = if release { version.to_string() } else { format!("{version} (development)") };
    format!(
        "NAME=\"Transom\"\nPRETTY_NAME=\"Transom {shown}\"\nID=transom\nVERSION=\"{shown}\"\nVERSION_ID={version}\nANSI_COLOR=\"1;36\"\nHOME_URL=\"https://transom.commandline.com.au/\"\nBUG_REPORT_URL=\"https://transom.commandline.com.au/report.html\"\n"
    )
}

/// The repository's last commit time (seconds), if it is a git checkout.
fn last_commit_time(src: &Path) -> Option<u64> {
    let out = Command::new("git").arg("-C").arg(src).args(["log", "-1", "--format=%ct"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_names_the_version() {
        let r = os_release_text("1.0", true);
        assert!(r.contains("PRETTY_NAME=\"Transom 1.0\"\n") && r.contains("VERSION=\"1.0\"\n") && r.contains("VERSION_ID=1.0\n"));
        let d = os_release_text("1.0", false);
        assert!(d.contains("PRETTY_NAME=\"Transom 1.0 (development)\"\n") && d.contains("VERSION_ID=1.0\n"));
    }

    #[test]
    fn dead_launchers_are_found() {
        let root = std::env::temp_dir().join(format!("tbuild-launchers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("usr/share/applications")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::create_dir_all(root.join("usr/lib/app")).unwrap();
        let exe = |p: &str| {
            fs::write(root.join(p), "#!/bin/sh\n").unwrap();
            fs::set_permissions(root.join(p), fs::Permissions::from_mode(0o755)).unwrap();
        };
        exe("usr/bin/notepad");
        exe("usr/lib/app/app");
        exe("usr/bin/wine");
        symlink("../lib/app/app", root.join("usr/bin/app")).unwrap();
        let entry = |name: &str, body: &str| fs::write(root.join("usr/share/applications").join(name), format!("[Desktop Entry]\nType=Application\nName=X\n{body}\n")).unwrap();
        entry("a-ok.desktop", "Exec=notepad %f");
        entry("b-link.desktop", "Exec=app %U");
        entry("c-cups.desktop", "Exec=htmlview http://localhost:631/");
        entry("d-missing.desktop", "Exec=/usr/bin/nothing");
        entry("e-wine.desktop", "Exec=wine start /unix %f\nNoDisplay=true");
        entry("f-tryexec.desktop", "Exec=notepad\nTryExec=gone");
        fs::write(root.join("usr/share/applications/g-link.desktop"), "[Desktop Entry]\nType=Link\nURL=x\n").unwrap();
        let dead = dead_launchers(&root);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(dead.len(), 4, "{dead:?}");
        assert!(dead[0].starts_with("usr/share/applications/c-cups.desktop: Exec=htmlview http://localhost:631/: CUPS"), "{dead:?}");
        assert!(dead[1].contains("d-missing.desktop: Exec=/usr/bin/nothing: no such program"), "{dead:?}");
        assert!(dead[2].contains("e-wine.desktop") && dead[2].contains("outside a bottle"), "{dead:?}");
        assert!(dead[3].contains("f-tryexec.desktop: TryExec=gone"), "{dead:?}");
    }
}
