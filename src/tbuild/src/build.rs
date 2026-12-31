//! Building one recipe: fetch, unpack, patch, run the build script, split the
//! result into runtime/dev/doc packages, strip, check shared-library needs,
//! and pack reproducible archives.

use crate::fetch;
use crate::glob::matches;
use crate::recipe::{self, Recipe, Style};
use crate::util::{bail, output, prune_empty_dirs, run, sha256_bytes, sha256_file, walk, Ctx, Paths, R};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use transom_ini::Document;

pub struct Options {
    pub force: bool,
    pub verify: bool,
    pub tests: bool,
    /// Runs the build script again in the tree a failed build left, without
    /// unpacking, patching or the prepare step, so make and the like only
    /// redo what didn't finish (for long builds such as the kernel that
    /// failed near the end). The result is published like any other build.
    pub resume: bool,
}

/// The packages a recipe can produce. 'lang' holds message translations, which
/// images include per language.
const KINDS: [&str; 4] = ["runtime", "dev", "doc", "lang"];

/// What one build produced, before it is published to /work/pkgs.
struct Built {
    /// kind -> (archive path, sha256, size)
    archives: BTreeMap<String, (PathBuf, String, u64)>,
    listing: String,
    provides: BTreeSet<String>,
    needs: BTreeSet<String>,
}

pub fn snapshot() -> String {
    fs::read_to_string("/etc/transom-snapshot").map(|s| s.trim().to_string()).unwrap_or_else(|_| "unknown".to_string())
}

/// SOURCE_DATE_EPOCH for a snapshot "YYYY/MM/DD": midnight UTC of that day.
pub fn snapshot_epoch(snapshot: &str) -> u64 {
    let parts: Vec<i64> = snapshot.split('/').filter_map(|p| p.parse().ok()).collect();
    let [y, m, d] = parts[..] else { return 0 };
    // Days from civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    ((era * 146_097 + doe - 719_468) * 86_400) as u64
}

pub fn read_manifest(paths: &Paths, name: &str) -> R<Option<Document>> {
    let file = paths.pkgs(name).join("manifest.ini");
    if !file.is_file() {
        return Ok(None);
    }
    Document::load(&file).map(Some).map_err(|e| e.to_string())
}

/// What a build of `r` depends on, as one hash: its recipe folder and local
/// sources, the shared defaults, the container snapshot, and its build
/// dependencies' own keys.
pub fn build_key(paths: &Paths, r: &recipe::Recipe, closure: &std::collections::BTreeSet<String>, snapshot: &str) -> R<String> {
    let mut key = r.own_key(paths, snapshot)?;
    for d in closure {
        let Some(m) = read_manifest(paths, d)? else { bail!("{} needs {d}, which hasn't been built yet (tools/tb build {} builds dependencies first)", r.name, r.name) };
        key.push_str(m.value("package", "key").unwrap_or(""));
    }
    Ok(sha256_bytes(key.as_bytes()))
}

/// Whether a built package no longer matches its own recipe (a new source
/// commit, a changed patch or file), keeping the snapshot it was built
/// from. Dependencies rebuilt since don't count (as builds have always
/// allowed), and a package built before manifests recorded recipe_key is
/// taken as matching.
pub fn out_of_date(paths: &Paths, name: &str) -> R<bool> {
    let Some(m) = read_manifest(paths, name)? else { return Ok(false) };
    let Some(recorded) = m.value("package", "recipe_key") else { return Ok(false) };
    let r = recipe::load(paths, name)?;
    let snap = m.value("package", "snapshot").unwrap_or("").to_string();
    Ok(r.own_key(paths, &snap)? != recorded)
}

pub fn build_one(paths: &Paths, name: &str, opts: &Options) -> R<()> {
    // One build per recipe at a time: two would share (and wreck) the build folder.
    let locks = paths.work.join("locks");
    fs::create_dir_all(&locks).ctx(|| "creating lock folder".to_string())?;
    let lock = fs::File::create(locks.join(format!("{name}.lock"))).ctx(|| "creating lock file".to_string())?;
    if lock.try_lock().is_err() {
        bail!("{name} is already being built by another tbuild; wait for it to finish");
    }
    let snap = snapshot();
    let r = recipe::load(paths, name)?;
    let closure = recipe::build_closure(paths, &r)?;

    let key = build_key(paths, &r, &closure, &snap)?;
    if !opts.force && !opts.verify {
        if let Some(m) = read_manifest(paths, name)? {
            if m.value("package", "key") == Some(key.as_str()) {
                println!("tbuild: {name} {} is up to date", r.full_version());
                return Ok(());
            }
        }
    }

    if !r.tools.is_empty() {
        println!("tbuild: installing build tools: {}", r.tools.join(" "));
        fs::create_dir_all(paths.pacman_cache()).ctx(|| "creating pacman cache".to_string())?;
        run(Command::new("pacman").args(["-S", "--needed", "--noconfirm", "--noprogressbar", "--cachedir"]).arg(paths.pacman_cache()).args(&r.tools))?;
    }
    for d in &closure {
        install_built(paths, d)?;
    }
    if !closure.is_empty() {
        run(&mut Command::new("ldconfig"))?;
    }

    if opts.resume && opts.verify {
        bail!("--resume and --verify can't be combined: a reproducibility check needs two builds from scratch");
    }
    let epoch = snapshot_epoch(&snap);
    let first = build_into(paths, &r, epoch, opts)?;
    if opts.verify {
        let keep = paths.work.join("verify").join(name);
        let _ = fs::remove_dir_all(&keep);
        fs::create_dir_all(&keep).ctx(|| format!("creating {}", keep.display()))?;
        let first = move_archives(first, &keep)?;
        println!("tbuild: building {name} a second time to check it is reproducible");
        let second = build_into(paths, &r, epoch, opts)?;
        compare(&first, &second)?;
        println!("tbuild: {name} is reproducible: both builds are byte-for-byte identical");
        publish(paths, &r, &key, &snap, second)?;
        let _ = fs::remove_dir_all(&keep);
    } else {
        publish(paths, &r, &key, &snap, first)?;
    }
    Ok(())
}

/// Unpacks everything a recipe builds against over the container, as a build
/// would, for compiling Transom's own programs by hand.
pub fn install_deps(paths: &Paths, name: &str) -> R<()> {
    let r = recipe::load(paths, name)?;
    for d in recipe::build_closure(paths, &r)? {
        install_built(paths, &d)?;
    }
    run(&mut Command::new("ldconfig"))
}

/// Unpacks a built package (runtime and dev parts) over the build container's
/// root, so later builds compile and link against our version.
fn install_built(paths: &Paths, name: &str) -> R<()> {
    let m = read_manifest(paths, name)?.ok_or_else(|| format!("{name} is not built"))?;
    for kind in ["runtime", "dev"] {
        if let Some(file) = m.value("files", kind) {
            let path = paths.pkgs(name).join(file);
            run(Command::new("tar").args(["--zstd", "-xpf"]).arg(&path).args(["-C", "/", "--keep-directory-symlink", "--no-overwrite-dir"]))?;
        }
    }
    Ok(())
}

fn build_into(paths: &Paths, r: &Recipe, epoch: u64, opts: &Options) -> R<Built> {
    let root = paths.build(&r.name);
    if opts.resume {
        if !root.join("src").is_dir() {
            bail!("{} has no build tree to resume; build it without --resume", r.name);
        }
        for sub in ["dest", "out"] {
            let d = root.join(sub);
            if d.exists() {
                fs::remove_dir_all(&d).ctx(|| format!("clearing {}", d.display()))?;
            }
            fs::create_dir_all(&d).ctx(|| format!("creating {}", d.display()))?;
        }
        println!("tbuild: resuming {} in the tree the last build left", r.name);
    } else {
        if root.exists() {
            fs::remove_dir_all(&root).ctx(|| format!("clearing {}", root.display()))?;
        }
        for sub in ["src", "obj", "dest", "extra", "home", "out"] {
            fs::create_dir_all(root.join(sub)).ctx(|| format!("creating {}", root.join(sub).display()))?;
        }
    }

    let src = if opts.resume { resumed_src(r, &root)? } else { unpack_all(paths, r, &root)? };

    let script = compose_script(r, opts);
    let script_file = root.join("build.sh");
    fs::write(&script_file, &script).ctx(|| "writing build.sh".to_string())?;
    let jobs = r.jobs.unwrap_or_else(default_jobs);
    let dest = root.join("dest");
    println!("tbuild: building {} {} ({} jobs, log in {})", r.name, r.full_version(), jobs, root.join("build.log").display());
    // Build scripts run as the unprivileged 'builder' user, never as root.
    run(Command::new("chown").args(["-R", "builder:builder"]).arg(&root))?;
    let mut cmd = Command::new("setpriv");
    cmd.args(["--reuid=builder", "--regid=builder", "--init-groups", "--"])
        .arg("bash")
        .arg(&script_file)
        .env_clear()
        .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin")
        .env("HOME", root.join("home"))
        .env("LC_ALL", "C.UTF-8")
        .env("TZ", "UTC")
        .env("NAME", &r.name)
        .env("VERSION", &r.version)
        .env("RELEASE", r.release.to_string())
        .env("SRC", &src)
        .env("BUILD", root.join("obj"))
        .env("DEST", &dest)
        .env("EXTRA", root.join("extra"))
        .env("RECIPE", &r.dir)
        .env("LOG", root.join("build.log"))
        .env("JOBS", jobs.to_string())
        .env("SOURCE_DATE_EPOCH", epoch.to_string())
        .env("RUN_CHECKS", if opts.tests { "1" } else { "0" });
    for (k, v) in &r.flags {
        cmd.env(k.to_ascii_uppercase(), v);
    }
    run(&mut cmd).map_err(|e| format!("{e}\nbuild of {} failed; see {}", r.name, root.join("build.log").display()))?;

    let out = root.join("out");
    split(r, &dest, &out)?;
    clear_setuid(r, &out)?;
    if r.strip {
        strip_tree(&out)?;
    }
    let (provides, needs_by_file) = elf_scan(&out)?;
    let needs: BTreeSet<String> = needs_by_file.values().flatten().cloned().collect();
    check_needs(paths, r, &provides, &needs_by_file)?;

    let mut archives = BTreeMap::new();
    let mut listing = String::new();
    for kind in KINDS {
        let tree = out.join(kind);
        let files = walk(&tree)?;
        if files.is_empty() {
            continue;
        }
        listing.push_str(&format!("[{kind}]\n"));
        for rel in &files {
            listing.push_str(&describe_file(&tree, rel)?);
        }
        let suffix = if kind == "runtime" { String::new() } else { format!("-{kind}") };
        let archive = root.join(format!("{}{}-{}.tar.zst", r.name, suffix, r.full_version()));
        pack(&tree, &archive, epoch)?;
        let size = fs::metadata(&archive).ctx(|| "sizing archive".to_string())?.len();
        archives.insert(kind.to_string(), (archive.clone(), sha256_file(&archive)?, size));
    }
    if archives.is_empty() {
        bail!("{} installed nothing into $DEST", r.name);
    }
    Ok(Built { archives, listing, provides, needs })
}

/// Unpacks the sources and applies the patches; returns the source folder.
fn unpack_all(paths: &Paths, r: &Recipe, root: &Path) -> R<PathBuf> {
    let cached = fetch::fetch(paths, r)?;
    let src = match r.sources.first() {
        Some(main) if main.id == "main" => fetch::unpack(r, main, &cached[0], &root.join("src"))?,
        _ if !r.local.is_empty() => {
            // Transom's own programs: copy the listed repository paths.
            let dir = root.join("src").join(&r.name);
            for l in &r.local {
                let to = dir.join(l);
                fs::create_dir_all(to.parent().unwrap()).ctx(|| format!("creating folder for {l}"))?;
                run(Command::new("cp").args(["-a", "--no-preserve=ownership"]).arg(paths.at(l)).arg(&to))?;
            }
            dir
        }
        _ => root.join("src"),
    };
    for (s, file) in r.sources.iter().zip(&cached).filter(|(s, _)| s.id != "main") {
        if s.is_git() {
            fetch::unpack(r, s, file, &root.join("extra"))?;
        } else {
            fs::copy(file, root.join("extra").join(s.file_name())).ctx(|| format!("copying {}", s.file_name()))?;
        }
    }
    for p in &r.patches {
        println!("tbuild: applying {p}");
        run(Command::new("patch").args(["-Np1", "-s", "-d"]).arg(&src).arg("-i").arg(r.dir.join(p)))?;
    }
    Ok(src)
}

/// The source folder of an earlier build, found as unpack_all made it.
fn resumed_src(r: &Recipe, root: &Path) -> R<PathBuf> {
    let src = root.join("src");
    match r.sources.first() {
        Some(main) if main.id == "main" && main.is_git() => Ok(src.join(format!("{}-{}", r.name, r.version))),
        Some(main) if main.id == "main" => {
            let entries: Vec<PathBuf> = fs::read_dir(&src).ctx(|| format!("listing {}", src.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
            match entries.as_slice() {
                [one] if one.is_dir() => Ok(one.clone()),
                _ => Ok(src),
            }
        }
        _ if !r.local.is_empty() => Ok(src.join(&r.name)),
        _ => Ok(src),
    }
}

/// Parallel jobs: one per CPU, but no more than one per 1.5 GB of available
/// memory, so big compiles (gcc, the kernel) can't run the PC out of memory.
/// TRANSOM_JOBS overrides it.
fn default_jobs() -> u32 {
    if let Some(n) = std::env::var("TRANSOM_JOBS").ok().and_then(|v| v.parse().ok()) {
        return n;
    }
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get() as u32);
    let avail_kb: u64 = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| m.lines().find_map(|l| l.strip_prefix("MemAvailable:").map(|v| v.trim().trim_end_matches("kB").trim().parse().unwrap_or(0))))
        .unwrap_or(0);
    let by_memory = (avail_kb / (1536 * 1024)).max(1) as u32;
    cpus.min(by_memory)
}

fn compose_script(r: &Recipe, opts: &Options) -> String {
    let mut s = String::from(
        "# Generated by tbuild from recipe.ini. Run inside the build container.\n\
         set -euo pipefail\n\
         umask 022\n\
         exec > >(tee -a \"$LOG\") 2>&1\n\
         cd \"$SRC\"\n",
    );
    let section = |s: &mut String, title: &str, body: &str| {
        s.push_str(&format!("\n# --- {title}\n{body}\n"));
    };
    if let Some(p) = r.prepare.as_ref().filter(|_| !opts.resume) {
        section(&mut s, "prepare", p);
        s.push_str("cd \"$SRC\"\n");
    }
    let conf = &r.configure;
    let body = match r.style {
        Style::Autotools => {
            let (dir, cd) = if r.out_of_tree { ("\"$SRC\"", "cd \"$BUILD\"\n") } else { (".", "") };
            format!(
                "{cd}{dir}/configure --prefix=/usr --sysconfdir=/etc --localstatedir=/var --libdir=/usr/lib --libexecdir=/usr/lib --sbindir=/usr/bin {conf}\n\
                 make -j\"$JOBS\"\n{}\
                 make DESTDIR=\"$DEST\" install",
                check_line(r, opts, "make check")
            )
        }
        Style::Meson => format!(
            "meson setup \"$BUILD\" \"$SRC\" --prefix=/usr --libexecdir=lib --sbindir=bin --buildtype=plain --auto-features=disabled --wrap-mode=nodownload -Db_pie=true {conf}\n\
             meson compile -C \"$BUILD\" -j \"$JOBS\"\n{}\
             meson install -C \"$BUILD\" --destdir \"$DEST\" --no-rebuild",
            check_line(r, opts, "meson test -C \"$BUILD\"")
        ),
        Style::Cmake => format!(
            "cmake -S \"$SRC\" -B \"$BUILD\" -G Ninja -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_BUILD_TYPE=None {conf}\n\
             cmake --build \"$BUILD\" -j \"$JOBS\"\n{}\
             DESTDIR=\"$DEST\" cmake --install \"$BUILD\"",
            check_line(r, opts, "ctest --test-dir \"$BUILD\"")
        ),
        Style::Make => format!(
            "make -j\"$JOBS\" {conf}\n{}make DESTDIR=\"$DEST\" PREFIX=/usr {conf} install",
            check_line(r, opts, "make check")
        ),
        Style::Custom => r.script.clone().unwrap_or_default(),
    };
    section(&mut s, &format!("build ({:?})", r.style).to_lowercase(), &body);
    if r.style == Style::Custom {
        if let (true, Some(c)) = (opts.tests, &r.check) {
            section(&mut s, "check", &format!("cd \"$SRC\"\n{c}"));
        }
    }
    if let Some(p) = &r.post_install {
        section(&mut s, "post_install", &format!("cd \"$SRC\"\n{p}"));
    }
    s
}

fn check_line(r: &Recipe, opts: &Options, default: &str) -> String {
    if !opts.tests {
        return String::new();
    }
    format!("{}\n", r.check.as_deref().unwrap_or(default))
}

/// Sorts installed files into out/runtime, out/dev, out/doc and out/lang, deleting 'drop' matches.
fn split(r: &Recipe, dest: &Path, out: &Path) -> R<()> {
    let any = |pats: &[String], p: &str| pats.iter().any(|pat| matches(pat, p));
    // Folders the package installed empty on purpose (sshd's privilege
    // separation folder, usr/lib/locale ...), found before files move out.
    let mut empty = Vec::new();
    for rel in walk_dirs(dest)? {
        if fs::read_dir(dest.join(&rel)).ctx(|| format!("listing {}", rel.display()))?.next().is_none() {
            empty.push(rel);
        }
    }
    for rel in walk(dest)? {
        let p = rel.to_string_lossy().replace('\\', "/");
        let top = p.split('/').next().unwrap_or("");
        if !["usr", "etc", "var"].contains(&top) {
            bail!("{} installed '{p}': Transom uses a merged /usr, so files belong under usr/ (or etc/ for default config)", r.name);
        }
        let from = dest.join(&rel);
        if any(&r.split.drop, &p) {
            fs::remove_file(&from).ctx(|| format!("removing {p}"))?;
            continue;
        }
        let meta = fs::symlink_metadata(&from).ctx(|| format!("inspecting {p}"))?;
        let file_name = rel.file_name().unwrap().to_string_lossy();
        // libfoo.so (no version) is only for the linker when it's a symlink or a
        // linker script; a real library with that name is needed at run time.
        let link_name = p.starts_with("usr/lib/") && !p["usr/lib/".len()..].contains('/') && file_name.starts_with("lib") && file_name.ends_with(".so");
        let dev_lib = link_name && (meta.file_type().is_symlink() || file_kind(&from)? == Kind::Other);
        let kind = if any(&r.split.keep, &p) {
            "runtime"
        } else if dev_lib || any(&r.split.dev, &p) {
            "dev"
        } else if any(&r.split.doc, &p) {
            "doc"
        } else if any(&r.split.lang, &p) {
            "lang"
        } else {
            "runtime"
        };
        let to = out.join(kind).join(&rel);
        fs::create_dir_all(to.parent().unwrap()).ctx(|| format!("creating folder for {p}"))?;
        fs::rename(&from, &to).ctx(|| format!("moving {p}"))?;
    }
    prune_empty_dirs(dest)?;
    for rel in empty {
        let p = rel.to_string_lossy().replace('\\', "/");
        if !any(&r.split.drop, &p) {
            fs::create_dir_all(out.join("runtime").join(&rel)).ctx(|| "keeping empty folder".to_string())?;
        }
    }
    Ok(())
}

/// Removes setuid/setgid bits from every file except those the recipe lists in
/// [split] setuid, so no program gains extra privileges without it showing in
/// a recipe.
fn clear_setuid(r: &Recipe, out: &Path) -> R<()> {
    for rel in walk(out)? {
        let path = out.join(&rel);
        let meta = fs::symlink_metadata(&path).ctx(|| "inspecting".to_string())?;
        let mode = meta.permissions().mode();
        if !meta.file_type().is_file() || mode & 0o6000 == 0 {
            continue;
        }
        let p = rel.to_string_lossy();
        let p = p.split_once('/').map_or(&*p, |(_, rest)| rest);
        if r.split.setuid.iter().any(|pat| matches(pat, p)) {
            println!("tbuild: keeping setuid/setgid on {p} (listed in the recipe)");
            continue;
        }
        println!("tbuild: removing setuid/setgid from {p}");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode & !0o6000)).ctx(|| "clearing setuid".to_string())?;
    }
    Ok(())
}

fn walk_dirs(root: &Path) -> R<Vec<PathBuf>> {
    let mut out = Vec::new();
    fn go(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> R<()> {
        for e in fs::read_dir(dir).ctx(|| format!("listing {}", dir.display()))? {
            let e = e.ctx(|| "listing".to_string())?;
            if e.file_type().ctx(|| "inspecting".to_string())?.is_dir() {
                out.push(e.path().strip_prefix(root).unwrap().to_path_buf());
                go(root, &e.path(), out)?;
            }
        }
        Ok(())
    }
    if root.exists() {
        go(root, root, &mut out)?;
    }
    Ok(out)
}

#[derive(PartialEq)]
enum Kind {
    Elf(u16),
    Archive,
    Other,
}

fn file_kind(path: &Path) -> R<Kind> {
    let mut head = [0u8; 18];
    let mut f = fs::File::open(path).ctx(|| format!("opening {}", path.display()))?;
    let n = f.read(&mut head).ctx(|| format!("reading {}", path.display()))?;
    if n >= 18 && head[..4] == *b"\x7fELF" {
        return Ok(Kind::Elf(u16::from_le_bytes([head[16], head[17]])));
    }
    if n >= 8 && head[..8] == *b"!<arch>\n" {
        return Ok(Kind::Archive);
    }
    Ok(Kind::Other)
}

fn strip_tree(out: &Path) -> R<()> {
    for rel in walk(out)? {
        let path = out.join(&rel);
        let meta = fs::symlink_metadata(&path).ctx(|| "inspecting".to_string())?;
        if !meta.file_type().is_file() {
            continue;
        }
        let mode = match file_kind(&path)? {
            Kind::Elf(1) | Kind::Archive => "--strip-debug",
            Kind::Elf(2 | 3) => "--strip-unneeded",
            _ => continue,
        };
        let perms = meta.permissions();
        if perms.mode() & 0o200 == 0 {
            fs::set_permissions(&path, fs::Permissions::from_mode(perms.mode() | 0o200)).ctx(|| "making writable".to_string())?;
        }
        run(Command::new("strip").arg(mode).arg("-D").arg(&path))?;
        fs::set_permissions(&path, perms).ctx(|| "restoring permissions".to_string())?;
    }
    Ok(())
}

/// Library names the package provides (SONAMEs) and, per runtime file, the libraries it needs.
fn elf_scan(out: &Path) -> R<(BTreeSet<String>, BTreeMap<String, Vec<String>>)> {
    let mut provides = BTreeSet::new();
    let mut needs = BTreeMap::new();
    for kind in ["runtime", "dev"] {
        let tree = out.join(kind);
        for rel in walk(&tree)? {
            let path = tree.join(&rel);
            if !fs::symlink_metadata(&path).ctx(|| "inspecting".to_string())?.file_type().is_file() {
                continue;
            }
            if !matches!(file_kind(&path)?, Kind::Elf(2 | 3)) {
                continue;
            }
            let text = output(Command::new("readelf").arg("-dW").arg(&path))?;
            let mut file_needs = Vec::new();
            for line in text.lines() {
                let lib = line.split_once('[').and_then(|(_, rest)| rest.split_once(']')).map(|(l, _)| l.to_string());
                if line.contains("(SONAME)") {
                    provides.extend(lib);
                } else if line.contains("(NEEDED)") && kind == "runtime" {
                    file_needs.extend(lib);
                }
            }
            if !file_needs.is_empty() {
                needs.insert(rel.to_string_lossy().into_owned(), file_needs);
            }
        }
    }
    Ok((provides, needs))
}

/// Every library a runtime file needs must come from this package or one of
/// its run dependencies; otherwise the Transom image would be missing it.
fn check_needs(paths: &Paths, r: &Recipe, own: &BTreeSet<String>, needs: &BTreeMap<String, Vec<String>>) -> R<()> {
    let mut available = own.clone();
    for d in recipe::runtime_closure(paths, r)? {
        if let Some(m) = read_manifest(paths, &d)? {
            if let Some(e) = m.get("elf", "provides") {
                available.extend(e.as_list());
            }
        }
    }
    let mut problems = Vec::new();
    for (file, libs) in needs {
        for lib in libs {
            if !available.contains(lib) {
                problems.push(format!("  {file} needs {lib}"));
            }
        }
    }
    if !problems.is_empty() {
        bail!(
            "{}: these libraries are needed but no run dependency provides them:\n{}\nAdd the recipe that provides each to [depends] run, or turn the feature off in the build if it's unwanted\n(it was probably picked up from the build container; 'pacman -Qo <file>' there shows the Arch package).",
            r.name,
            problems.join("\n")
        );
    }
    Ok(())
}

fn describe_file(tree: &Path, rel: &Path) -> R<String> {
    let path = tree.join(rel);
    let meta = fs::symlink_metadata(&path).ctx(|| "inspecting".to_string())?;
    let p = rel.to_string_lossy();
    if meta.file_type().is_symlink() {
        let target = fs::read_link(&path).ctx(|| "reading link".to_string())?;
        return Ok(format!("link {p} -> {}\n", target.display()));
    }
    Ok(format!("{} {:04o} {} {p}\n", sha256_file(&path)?, meta.mode() & 0o7777, meta.len()))
}

fn pack(tree: &Path, archive: &Path, epoch: u64) -> R<()> {
    let script = format!(
        "set -euo pipefail; tar --sort=name --format=gnu --owner=0 --group=0 --numeric-owner --mtime=@{epoch} -C '{}' -cf - . | zstd -q -19 -T1 -o '{}'",
        tree.display(),
        archive.display()
    );
    run(Command::new("bash").arg("-c").arg(script))
}

fn move_archives(b: Built, to: &Path) -> R<Built> {
    let mut archives = BTreeMap::new();
    for (kind, (path, hash, size)) in b.archives {
        let dest = to.join(path.file_name().unwrap());
        fs::rename(&path, &dest).ctx(|| "moving archive".to_string())?;
        archives.insert(kind, (dest, hash, size));
    }
    Ok(Built { archives, ..b })
}

fn compare(a: &Built, b: &Built) -> R<()> {
    let same = a.archives.len() == b.archives.len() && a.archives.iter().zip(&b.archives).all(|((ka, (_, ha, _)), (kb, (_, hb, _)))| ka == kb && ha == hb);
    if same {
        return Ok(());
    }
    let left: BTreeSet<&str> = a.listing.lines().collect();
    let right: BTreeSet<&str> = b.listing.lines().collect();
    let diff: Vec<String> = left.symmetric_difference(&right).map(|l| format!("  {l}")).collect();
    bail!("the two builds differ, so the build is not reproducible:\n{}", if diff.is_empty() { "  (same files; archive metadata differs)".to_string() } else { diff.join("\n") });
}

fn publish(paths: &Paths, r: &Recipe, key: &str, snapshot: &str, b: Built) -> R<()> {
    let dir = paths.pkgs(&r.name);
    if dir.exists() {
        fs::remove_dir_all(&dir).ctx(|| format!("clearing {}", dir.display()))?;
    }
    fs::create_dir_all(&dir).ctx(|| format!("creating {}", dir.display()))?;
    let mut m = format!(
        "; Written by tbuild. Do not edit: rebuild with tools/tb build {name}.\n\
         [package]\nname = {name}\nversion = {version}\nrelease = {release}\nkey = {key}\nrecipe_key = {recipe_key}\nsnapshot = {snapshot}\nlicence = {licence}\nhomepage = {homepage}\nsummary = {summary}\n\n[files]\n",
        name = r.name,
        version = r.version,
        release = r.release,
        recipe_key = r.own_key(paths, snapshot)?,
        licence = r.licence,
        homepage = r.homepage,
        summary = r.summary
    );
    let mut sizes = String::new();
    for (kind, (path, hash, size)) in &b.archives {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        fs::rename(path, dir.join(&file)).ctx(|| format!("publishing {file}"))?;
        m.push_str(&format!("{kind} = {file}\n{kind}_sha256 = {hash}\n"));
        sizes.push_str(&format!("{kind} {size} bytes; "));
    }
    let join = |s: &BTreeSet<String>| s.iter().cloned().collect::<Vec<_>>().join(", ");
    m.push_str(&format!("\n[depends]\nrun = {}\n\n[elf]\nprovides = {}\nneeds = {}\n", r.run_deps.join(", "), join(&b.provides), join(&b.needs)));
    fs::write(dir.join("manifest.ini"), m).ctx(|| "writing manifest".to_string())?;
    fs::write(dir.join("files.txt"), &b.listing).ctx(|| "writing file list".to_string())?;
    println!("tbuild: built {} {} ({})", r.name, r.full_version(), sizes.trim_end_matches("; "));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn epoch_from_snapshot() {
        assert_eq!(super::snapshot_epoch("1970/01/01"), 0);
        assert_eq!(super::snapshot_epoch("2026/10/17"), 1_792_195_200);
        assert_eq!(super::snapshot_epoch("2000/03/01"), 951_868_800);
    }
}
