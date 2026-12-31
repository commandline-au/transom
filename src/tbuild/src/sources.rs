//! `tbuild sources <image>`: the corresponding source of every package an
//! image ships, one archive per package, for publishing with each release
//! (GPL, LGPL and AGPL need it; docs/recipes.md, "Sources of a release").

use crate::recipe::{self, Recipe};
use crate::util::{bail, run, sha256_file, Ctx, Paths, R};
use crate::{build, fetch, image};
use std::fs;
use std::path::Path;
use std::process::Command;

/// GitHub Releases takes files under 2 GiB.
const MAX_ARCHIVE: u64 = 2 << 30;

/// What became of one package.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Archived { file: String, size: u64, sha256: String },
    NotPublished(String),
    TooBig { file: String, size: u64 },
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    /// "version-release".
    pub version: String,
    pub licence: String,
    pub outcome: Outcome,
}

pub fn sources(paths: &Paths, image_name: &str) -> R<()> {
    let shipped = image::shipped(paths, image_name)?;
    let snap = build::snapshot();
    let epoch = build::snapshot_epoch(&snap);
    let out = paths.work.join("out").join(format!("{image_name}-sources"));
    if out.exists() {
        fs::remove_dir_all(&out).ctx(|| format!("clearing {}", out.display()))?;
    }
    fs::create_dir_all(&out).ctx(|| format!("creating {}", out.display()))?;
    let stage_root = paths.work.join("tmp").join(format!("sources-{image_name}"));
    let commit = repo_commit(&paths.repo);
    println!("tbuild: sources of {} {}: {} packages, into {}", shipped.name, shipped.version, shipped.packages.len(), out.display());

    let mut entries = Vec::new();
    for p in &shipped.packages {
        let r = recipe::load(paths, p)?;
        let version = r.full_version();
        let licence = r.licence.clone();
        let outcome = if !is_open(&licence) {
            let why = if licence.is_empty() { "no licence in the recipe".to_string() } else { licence.clone() };
            println!("tbuild: {p}: not published ({why})");
            Outcome::NotPublished(why)
        } else {
            let file = format!("{}-{version}-source.tar.zst", r.name);
            let archive = out.join(&file);
            pack(paths, &r, &stage_root, &archive, epoch, &snap, commit.as_deref())?;
            let size = fs::metadata(&archive).ctx(|| format!("sizing {}", archive.display()))?.len();
            if size >= MAX_ARCHIVE {
                fs::remove_file(&archive).ctx(|| format!("removing {}", archive.display()))?;
                println!("tbuild: {p}: {file} is {} MB, over GitHub's 2 GiB a file", size >> 20);
                Outcome::TooBig { file, size }
            } else {
                let sha256 = sha256_file(&archive)?;
                println!("tbuild: {p}: {file} ({} MB)", size >> 20);
                Outcome::Archived { file, size, sha256 }
            }
        };
        let open = matches!(outcome, Outcome::Archived { .. } | Outcome::TooBig { .. });
        entries.push(Entry { name: r.name.clone(), version: version.clone(), licence, outcome });
        // The corresponding source of a ready-made binary it ships, as
        // downloaded: its own file (Chromium's alone is near 2 GiB).
        for p in r.published.iter().filter(|_| open) {
            let id = p.source.id.trim_start_matches("published.");
            let file = format!("{}-{version}-{}", r.name, p.file);
            let cached = fetch::fetch_one(paths, &r, &p.source)?;
            let to = out.join(&file);
            if fs::hard_link(&cached, &to).is_err() {
                fs::copy(&cached, &to).ctx(|| format!("copying {}", cached.display()))?;
            }
            let size = fs::metadata(&to).ctx(|| format!("sizing {}", to.display()))?.len();
            let outcome = if size >= MAX_ARCHIVE {
                fs::remove_file(&to).ctx(|| format!("removing {}", to.display()))?;
                println!("tbuild: {}: {file} is {} MB, over GitHub's 2 GiB a file", r.name, size >> 20);
                Outcome::TooBig { file, size }
            } else {
                println!("tbuild: {}: {file} ({} MB, published with it)", r.name, size >> 20);
                Outcome::Archived { sha256: sha256_file(&to)?, file, size }
            };
            entries.push(Entry { name: format!("{} ({id})", r.name), version: version.clone(), licence: p.licence.clone(), outcome });
        }
    }
    let _ = fs::remove_dir_all(&stage_root);

    fs::write(out.join("SOURCES.txt"), index(image_name, &shipped.name, &shipped.version, &snap, &entries)).ctx(|| "writing SOURCES.txt".to_string())?;
    fs::write(out.join("SHA256SUMS"), sha256sums(&entries)).ctx(|| "writing SHA256SUMS".to_string())?;
    let (n, bytes) = totals(&entries);
    let not: Vec<&str> = entries.iter().filter(|e| matches!(e.outcome, Outcome::NotPublished(_))).map(|e| e.name.as_str()).collect();
    println!("tbuild: {} ({n} archives, {} MB in all); not published: {}", out.display(), bytes >> 20, if not.is_empty() { "none".to_string() } else { not.join(", ") });
    let big: Vec<String> = entries
        .iter()
        .filter_map(|e| match &e.outcome {
            Outcome::TooBig { file, size } => Some(format!("{} ({file}, {} MB)", e.name, size >> 20)),
            _ => None,
        })
        .collect();
    if !big.is_empty() {
        bail!("source archives over GitHub's 2 GiB a file, left out: {}", big.join(", "));
    }
    Ok(())
}

/// Lays out one package's source and packs it: the recipe folder and the
/// shared defaults, every upstream source the recipe fetches (as downloaded,
/// checked again; git sources as a tar of the pinned commit), and the
/// repository paths a recipe of Transom's own code builds.
fn pack(paths: &Paths, r: &Recipe, stage_root: &Path, archive: &Path, epoch: u64, snap: &str, commit: Option<&str>) -> R<()> {
    let top = format!("{}-{}-source", r.name, r.full_version());
    let stage = stage_root.join(&top);
    if stage_root.exists() {
        fs::remove_dir_all(stage_root).ctx(|| format!("clearing {}", stage_root.display()))?;
    }
    fs::create_dir_all(stage.join("recipe")).ctx(|| format!("creating {}", stage.display()))?;
    run(Command::new("cp").args(["-a", "--no-preserve=ownership"]).arg(format!("{}/.", r.dir.display())).arg(stage.join("recipe")))?;
    fs::copy(paths.recipes().join("defaults.ini"), stage.join("defaults.ini")).ctx(|| "copying defaults.ini".to_string())?;

    let cached = fetch::fetch(paths, r)?;
    if !r.sources.is_empty() {
        fs::create_dir_all(stage.join("sources")).ctx(|| "creating sources folder".to_string())?;
    }
    for (s, file) in r.sources.iter().zip(&cached) {
        if s.is_git() {
            let commit = s.commit.as_deref().unwrap();
            let prefix = if s.id == "main" { format!("{}-{}", r.name, r.version) } else { format!("{}-{}", r.name, s.id) };
            let tar = stage.join("sources").join(format!("{prefix}-{}.tar", &commit[..commit.len().min(12)]));
            run(Command::new("git").arg("-C").arg(file).args(["archive", "--format=tar"]).arg(format!("--prefix={prefix}/")).arg("-o").arg(&tar).arg(commit))?;
        } else {
            let to = stage.join("sources").join(s.file_name());
            if fs::hard_link(file, &to).is_err() {
                fs::copy(file, &to).ctx(|| format!("copying {}", file.display()))?;
            }
        }
    }
    if !r.local.is_empty() {
        // Build folders (Cargo's target/, marked by its CACHEDIR.TAG) and
        // git's own folders stay out.
        let to = stage.join("local");
        fs::create_dir_all(&to).ctx(|| "creating local folder".to_string())?;
        let script = "set -euo pipefail; tar -C \"$1\" --exclude-vcs --exclude-caches-all --exclude=target -cf - \"${@:3}\" | tar -C \"$2\" -xf - --no-same-owner";
        for root in std::iter::once(&paths.repo).chain(&paths.extra) {
            let from: Vec<&String> = r.local.iter().filter(|l| paths.at(l) == root.join(l)).collect();
            if !from.is_empty() {
                run(Command::new("bash").arg("-c").arg(script).arg("copy-local").arg(root).arg(&to).args(from))?;
            }
        }
    }
    fs::write(stage.join("README.txt"), readme(r, snap, commit)).ctx(|| "writing README.txt".to_string())?;

    let script = format!(
        "set -euo pipefail; tar --sort=name --format=gnu --owner=0 --group=0 --numeric-owner --mtime=@{epoch} -C '{}' -cf - '{top}' | zstd -q -9 -T0 -o '{}'",
        stage_root.display(),
        archive.display()
    );
    let _ = fs::remove_file(archive);
    run(Command::new("bash").arg("-c").arg(script))?;
    fs::remove_dir_all(stage_root).ctx(|| format!("clearing {}", stage_root.display()))
}

fn readme(r: &Recipe, snap: &str, commit: Option<&str>) -> String {
    let mut s = format!("{} {}: the source of Transom's {} package.\nLicence: {}\n", r.name, r.full_version(), r.name, r.licence);
    if !r.homepage.is_empty() && !r.homepage.contains("example.invalid") {
        s.push_str(&format!("Upstream: {}\n", r.homepage));
    }
    s.push_str("\nrecipe/       the recipe (recipe.ini) with its patches and files, from\n              recipes/");
    s.push_str(&r.name);
    s.push_str(" in Transom's repository\ndefaults.ini  the build flags every recipe shares (recipes/defaults.ini)\n");
    if !r.sources.is_empty() {
        s.push_str("sources/      the upstream sources the recipe names, as downloaded and checked\n              against its sha256/sha512; a git source as a tar of the pinned commit\n");
    }
    if !r.local.is_empty() {
        s.push_str(&format!("local/        Transom's own code the recipe builds: {}\n", r.local.join(", ")));
    }
    if !r.published.is_empty() {
        s.push_str("\nPublished beside this archive (files of their own, as downloaded and\nchecked; SOURCES.txt lists them):\n");
        for p in &r.published {
            s.push_str(&format!("\n{}-{}-{}\n  from {}\n", r.name, r.full_version(), p.file, p.source.url));
            if !p.note.is_empty() {
                s.push_str(&format!("  {}\n", p.note));
            }
        }
    }
    s.push_str(&format!(
        "\nBuilt by tbuild (src/tbuild in Transom's repository) in the build container\n(build/Dockerfile), an Arch Linux snapshot of {snap}.{}\n",
        commit.map(|c| format!("\nTransom's repository was at commit {c}.")).unwrap_or_default()
    ));
    s
}

/// The repository's current commit, if it is a git checkout.
fn repo_commit(repo: &Path) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(repo).args(["rev-parse", "HEAD"]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|c| !c.is_empty())
}

fn totals(entries: &[Entry]) -> (usize, u64) {
    entries.iter().fold((0, 0), |(n, b), e| match &e.outcome {
        Outcome::Archived { size, .. } => (n + 1, b + size),
        _ => (n, b),
    })
}

/// SOURCES.txt: one line per package, in columns: package, version-release,
/// archive, bytes, sha256, licence (or why there is no archive).
pub fn index(image_name: &str, name: &str, version: &str, snap: &str, entries: &[Entry]) -> String {
    let mut s = format!(
        "; Sources of {name} {version} (image/{image_name}.ini): one archive for each package\n\
         ; it ships, holding the package's recipe, patches and upstream sources.\n\
         ; A row named \"package (id)\" is a file published with that package's:\n\
         ; the corresponding source of a ready-made binary it ships.\n\
         ; Written by `tbuild sources {image_name}` (build snapshot {snap}).\n\
         ; Packages whose licence isn't an open-source one are listed, not published.\n\n"
    );
    let rows: Vec<[String; 6]> = std::iter::once(["package", "version", "archive", "bytes", "sha256", "licence"].map(String::from))
        .chain(entries.iter().map(|e| {
            let dash = || "-".to_string();
            match &e.outcome {
                Outcome::Archived { file, size, sha256 } => [e.name.clone(), e.version.clone(), file.clone(), size.to_string(), sha256.clone(), e.licence.clone()],
                Outcome::NotPublished(why) => [e.name.clone(), e.version.clone(), dash(), dash(), dash(), format!("not published: {why}")],
                Outcome::TooBig { size, .. } => [e.name.clone(), e.version.clone(), dash(), size.to_string(), dash(), format!("left out: over 2 GiB ({})", e.licence)],
            }
        }))
        .collect();
    let mut widths = [0usize; 5];
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row.iter()) {
            *w = (*w).max(cell.len());
        }
    }
    for row in &rows {
        let mut line = String::new();
        for (i, cell) in row.iter().enumerate() {
            if i < 5 {
                // Sizes right-aligned, the rest left.
                if i == 3 {
                    line.push_str(&format!("{cell:>w$}  ", w = widths[i]));
                } else {
                    line.push_str(&format!("{cell:<w$}  ", w = widths[i]));
                }
            } else {
                line.push_str(cell);
            }
        }
        s.push_str(line.trim_end());
        s.push('\n');
    }
    let (n, bytes) = totals(entries);
    let not = entries.iter().filter(|e| !matches!(e.outcome, Outcome::Archived { .. })).count();
    s.push_str(&format!("\n{} packages: {n} archives ({bytes} bytes), {not} not published.\n", entries.len()));
    s
}

/// The archives' hashes, as `sha256sum -c` reads them.
pub fn sha256sums(entries: &[Entry]) -> String {
    entries
        .iter()
        .filter_map(|e| match &e.outcome {
            Outcome::Archived { file, sha256, .. } => Some(format!("{sha256}  {file}\n")),
            _ => None,
        })
        .collect()
}

/// Licence families (SPDX identifiers starting with these) that are open
/// source.
const OPEN_FAMILIES: &[&str] = &["GPL-", "LGPL-", "AGPL-", "MPL-", "Apache-", "BSD-", "MIT", "X11", "HPND", "CC0-", "OFL-", "AFL-", "EPL-", "Unicode-"];

/// Other open-source licences, as SPDX identifiers (and the few names
/// recipes use that aren't SPDX: libglvnd's "BSD-like", from Arch).
const OPEN: &[&str] = &[
    "0BSD", "ISC", "Zlib", "zlib-acknowledgement", "libtiff", "curl", "bzip2-1.0.6", "SSH-OpenSSH", "PSF-2.0", "Python-2.0", "OLDAP-2.8", "NCSA", "SGI-B-2.0",
    "Libpng", "libpng-2.0", "MS-PL", "FTL", "CC-BY-3.0", "CC-BY-4.0", "CC-BY-SA-3.0", "CC-BY-SA-4.0", "ICU", "NTP", "SMLNJ", "IJG", "Bitstream-Vera", "BSL-1.0",
    "Unlicense", "Artistic-2.0", "Vim", "Ruby", "OpenSSL", "SSLeay-standalone", "BSD-like",
];

/// Licences recipes name with LicenseRef- that are open source: X.Org's
/// MIT-style licences, public domain, and the like. Any other LicenseRef
/// (Quill's, NVIDIA's, Intel's microcode, linux-firmware's WHENCE) isn't.
const OPEN_REFS: &[&str] = &[
    "LicenseRef-PublicDomain",
    "LicenseRef-Sqlite",
    "LicenseRef-xkeyboard-config",
    "LicenseRef-xkbcomp",
    "LicenseRef-libxkbfile",
    "LicenseRef-libxext",
    "LicenseRef-libpciaccess",
    "LicenseRef-Adobe-Display-PostScript",
    "LicenseRef-DEC-3-Clause",
    "LicenseRef-HPND-sell-MIT-disclaimer-xserver",
    "LicenseRef-SCOWL",
    "LicenseRef-Reshade",
];

fn open_id(id: &str) -> bool {
    let id = id.trim_end_matches('+');
    if id.starts_with("LicenseRef-") {
        return OPEN_REFS.contains(&id);
    }
    OPEN.contains(&id) || OPEN_FAMILIES.iter().any(|f| id.starts_with(f))
}

/// Whether an SPDX licence expression is open source: every part joined by
/// AND must be, and at least one choice of each OR. An exception (WITH)
/// only adds permissions. Anything unknown or malformed counts as not open,
/// so the package is listed rather than quietly published.
pub fn is_open(expr: &str) -> bool {
    let spaced = expr.replace('(', " ( ").replace(')', " ) ");
    let toks: Vec<&str> = spaced.split_whitespace().collect();
    if toks.is_empty() {
        return false;
    }
    struct P<'a> {
        toks: Vec<&'a str>,
        at: usize,
        bad: bool,
    }
    impl<'a> P<'a> {
        fn peek(&self) -> Option<&'a str> {
            self.toks.get(self.at).copied()
        }
        fn is(&self, word: &str) -> bool {
            self.peek().is_some_and(|t| t.eq_ignore_ascii_case(word))
        }
        fn or(&mut self) -> bool {
            let mut v = self.and();
            while self.is("OR") {
                self.at += 1;
                let w = self.and();
                v = v || w;
            }
            v
        }
        fn and(&mut self) -> bool {
            let mut v = self.term();
            while self.is("AND") {
                self.at += 1;
                let w = self.term();
                v = v && w;
            }
            v
        }
        fn term(&mut self) -> bool {
            match self.peek() {
                Some("(") => {
                    self.at += 1;
                    let v = self.or();
                    if self.peek() == Some(")") {
                        self.at += 1;
                    } else {
                        self.bad = true;
                    }
                    v
                }
                Some(t) if t != ")" && !["AND", "OR", "WITH"].iter().any(|k| k.eq_ignore_ascii_case(t)) => {
                    self.at += 1;
                    if self.is("WITH") {
                        self.at += 1;
                        if self.peek().is_none_or(|t| t == "(" || t == ")") {
                            self.bad = true;
                        } else {
                            self.at += 1;
                        }
                    }
                    open_id(t)
                }
                _ => {
                    self.bad = true;
                    false
                }
            }
        }
    }
    let mut p = P { toks, at: 0, bad: false };
    let v = p.or();
    v && !p.bad && p.at == p.toks.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licences_are_classified() {
        for open in [
            "GPL-2.0-or-later",
            "LGPL-2.1-or-later AND MIT AND MS-PL AND Zlib",
            "GPL-2.0-or-later WITH SANE-exception AND MIT",
            "LicenseRef-NVIDIA-Driver OR MIT",
            "(LGPL-3.0-or-later OR GPL-2.0-or-later) AND GPL-3.0-or-later",
            "GPL-3.0-or-later AND BSD-3-Clause AND LicenseRef-SCOWL AND MPL-2.0 AND (GPL-3.0-only OR CC-BY-SA-3.0)",
            "LicenseRef-xkeyboard-config",
            "BSD-like",
            "Apache-2.0 WITH LLVM-exception",
            "GPL-2.0+",
        ] {
            assert!(is_open(open), "{open} should be open");
        }
        for closed in [
            "",
            "LicenseRef-Quill-1.0",
            "LicenseRef-NVIDIA-Driver AND (MIT OR GPL-2.0-only)",
            "LicenseRef-WHENCE",
            "LicenseRef-Intel-microcode",
            "GPL-2.0-only AND Proprietary",
            "MIT AND",
            "(MIT",
            "MIT OR OR GPL-2.0-only",
            "CC-BY-NC-4.0",
        ] {
            assert!(!is_open(closed), "{closed:?} should not count as open");
        }
    }

    #[test]
    fn index_lists_every_package() {
        let e = |name: &str, licence: &str, outcome: Outcome| Entry { name: name.into(), version: "1.0-1".into(), licence: licence.into(), outcome };
        let entries = vec![
            e("zlib", "Zlib", Outcome::Archived { file: "zlib-1.0-1-source.tar.zst".into(), size: 12345, sha256: "ab".repeat(32) }),
            e("quill", "LicenseRef-Quill-1.0", Outcome::NotPublished("LicenseRef-Quill-1.0".into())),
            e("huge", "MIT", Outcome::TooBig { file: "huge-1.0-1-source.tar.zst".into(), size: 3 << 30 }),
        ];
        let text = index("live", "transom-live", "0.1.0", "2026/11/30", &entries);
        let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with(';') && !l.is_empty()).collect();
        assert!(lines[0].starts_with("package  version  archive"), "{text}");
        assert!(lines[1].starts_with("zlib     1.0-1    zlib-1.0-1-source.tar.zst"), "{text}");
        assert!(lines[1].contains(&format!("     12345  {}  Zlib", "ab".repeat(32))), "{text}");
        assert!(lines[2].starts_with("quill    1.0-1    -") && lines[2].ends_with("not published: LicenseRef-Quill-1.0"), "{text}");
        assert!(lines[3].contains("3221225472") && lines[3].ends_with("left out: over 2 GiB (MIT)"), "{text}");
        assert_eq!(lines[4], "3 packages: 1 archives (12345 bytes), 2 not published.");
        assert!(text.contains("image/live.ini") && text.contains("transom-live 0.1.0"));
        assert_eq!(sha256sums(&entries), format!("{}  zlib-1.0-1-source.tar.zst\n", "ab".repeat(32)));
    }
}
