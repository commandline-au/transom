//! Downloads sources into the cache and checks them against the recipe's hashes.

use crate::recipe::{Recipe, Source};
use crate::util::{bail, run, sha256_file, sha512_file, Ctx, Paths, R};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Makes sure every source of `r` is in the cache and correct. Returns, in
/// recipe order, the cached file (tarballs) or mirror folder (git sources).
pub fn fetch(paths: &Paths, r: &Recipe) -> R<Vec<PathBuf>> {
    r.sources.iter().map(|s| fetch_one(paths, r, s)).collect()
}

/// One source into the cache (a [published.<id>] one too), checked.
pub fn fetch_one(paths: &Paths, r: &Recipe, s: &Source) -> R<PathBuf> {
    if s.is_git() {
        return fetch_git(paths, r, s);
    }
    let cache = paths.sources();
    fs::create_dir_all(&cache).ctx(|| format!("creating {}", cache.display()))?;
    let file = cache.join(s.file_name());
    if !file.is_file() {
        println!("tbuild: downloading {}", s.url);
        let part = file.with_extension("part");
        download(&s.url, &part)?;
        if let Some(sig) = &s.signature {
            check_signature(paths, r, s, sig, &part)?;
        }
        fs::rename(&part, &file).ctx(|| format!("saving {}", file.display()))?;
    }
    verify(r, s, &file)?;
    Ok(file)
}

fn download(url: &str, to: &Path) -> R<()> {
    run(Command::new("curl").args(["-fL", "--retry", "3", "--connect-timeout", "30", "-sS", "-o"]).arg(to).arg(url))
}

/// A throwaway GnuPG home holding only the recipe's allowed keys, which are
/// vendored in recipes/keys/<FINGERPRINT>.asc (reviewed in git, never fetched
/// from a keyserver at build time).
fn keyring(paths: &Paths, r: &Recipe, s: &Source) -> R<PathBuf> {
    let tmp = paths.work.join("tmp").join(format!("sig-{}-{}", r.name, s.id));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).ctx(|| "creating signature folder".to_string())?;
    fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o700)).ctx(|| "securing signature folder".to_string())?;
    for k in &s.keys {
        let key = paths.recipes().join("keys").join(format!("{k}.asc"));
        if !key.is_file() {
            bail!("{}: signing key {k} is not in recipes/keys/ (add {k}.asc, checking its fingerprint)", r.name);
        }
        run(Command::new("gpg").arg("--homedir").arg(&tmp).args(["--batch", "--quiet", "--import"]).arg(&key))?;
    }
    Ok(tmp)
}

/// True if GnuPG status output shows a valid signature by one of the allowed keys.
fn valid_by(status: &str, keys: &[String]) -> bool {
    status.lines().filter_map(|l| l.trim_start().strip_prefix("[GNUPG:] VALIDSIG ")).any(|l| {
        let fields: Vec<&str> = l.split_whitespace().collect();
        let (signing, primary) = (fields.first().copied().unwrap_or(""), fields.last().copied().unwrap_or(""));
        keys.iter().any(|k| k == signing || k == primary)
    })
}

/// Verifies a detached PGP signature against the recipe's allowed keys.
fn check_signature(paths: &Paths, r: &Recipe, s: &Source, sig_url: &str, file: &Path) -> R<()> {
    let home = keyring(paths, r, s)?;
    let sig = home.join("file.sig");
    download(sig_url, &sig)?;
    let signed = if s.signed_uncompressed {
        let plain = home.join("file.plain");
        let tool = [(".xz", "xz"), (".gz", "gzip"), (".zst", "zstd")]
            .iter()
            .find(|(ext, _)| s.url.ends_with(ext))
            .map(|(_, t)| *t)
            .ok_or_else(|| format!("{}: signed = uncompressed, but {} is not .xz/.gz/.zst", r.name, s.url))?;
        run(Command::new("bash").arg("-c").arg(format!("{tool} -dc '{}' > '{}'", file.display(), plain.display())))?;
        plain
    } else {
        file.to_path_buf()
    };
    let out = Command::new("gpg").arg("--homedir").arg(&home).args(["--batch", "--status-fd", "1", "--verify"]).arg(&sig).arg(&signed).output().ctx(|| "running gpg".to_string())?;
    let _ = fs::remove_dir_all(&home);
    if !valid_by(&String::from_utf8_lossy(&out.stdout), &s.keys) {
        bail!("{}: the signature on {} is NOT valid for keys {}\n{}", r.name, s.url, s.keys.join(", "), String::from_utf8_lossy(&out.stderr));
    }
    println!("tbuild: good signature on {}", s.file_name());
    Ok(())
}

/// Verifies a signed git tag against the recipe's allowed keys.
fn check_tag_signature(paths: &Paths, r: &Recipe, s: &Source, mirror: &Path, tag: &str) -> R<()> {
    let home = keyring(paths, r, s)?;
    let out = Command::new("git").arg("-C").arg(mirror).env("GNUPGHOME", &home).args(["verify-tag", "--raw", tag]).output().ctx(|| "running git verify-tag".to_string())?;
    let _ = fs::remove_dir_all(&home);
    if !valid_by(&String::from_utf8_lossy(&out.stderr), &s.keys) {
        bail!("{}: tag {tag} is NOT signed by keys {}\n{}", r.name, s.keys.join(", "), String::from_utf8_lossy(&out.stderr));
    }
    println!("tbuild: good signature on tag {tag}");
    Ok(())
}

/// Checks a downloaded file. A recipe without a hash fails, showing the hash to add.
pub fn verify(r: &Recipe, s: &Source, file: &Path) -> R<()> {
    let section = if s.id == "main" {
        "[source]".to_string()
    } else if s.id.starts_with("published.") {
        format!("[{}]", s.id)
    } else {
        format!("[source.{}]", s.id)
    };
    if s.sha256.is_none() && s.sha512.is_none() {
        bail!(
            "{}: {section} has no hash. After checking the download is genuine (signature, upstream page, Arch's PKGBUILD), add:\n  sha256 = {}\n  (or sha512 = {})",
            r.name,
            sha256_file(file)?,
            sha512_file(file)?
        );
    }
    let checks = [(&s.sha256, "sha256", sha256_file as fn(&Path) -> R<String>), (&s.sha512, "sha512", sha512_file)];
    for (want, kind, f) in checks {
        if let Some(want) = want {
            let got = f(file)?;
            if !got.eq_ignore_ascii_case(want) {
                let _ = fs::rename(file, file.with_extension("bad"));
                bail!("{}: {section} {kind} mismatch for {}\n  recipe: {want}\n  file:   {got}\n(file moved aside as .bad)", r.name, s.url);
            }
        }
    }
    Ok(())
}

fn fetch_git(paths: &Paths, r: &Recipe, s: &Source) -> R<PathBuf> {
    let url = s.url.trim_start_matches("git+");
    let commit = s.commit.as_deref().unwrap();
    let mirror = paths.git_cache().join(format!("{}-{}.git", r.name, s.id));
    let has_commit = |m: &Path| {
        m.is_dir()
            && Command::new("git").arg("-C").arg(m).args(["cat-file", "-e"]).arg(format!("{commit}^{{commit}}")).status().is_ok_and(|s| s.success())
    };
    if !has_commit(&mirror) {
        if mirror.is_dir() {
            println!("tbuild: updating git mirror of {url}");
            run(Command::new("git").arg("-C").arg(&mirror).args(["fetch", "--quiet", "--prune", "origin"]))?;
        } else {
            println!("tbuild: cloning {url}");
            fs::create_dir_all(paths.git_cache()).ctx(|| "creating git cache".to_string())?;
            run(Command::new("git").args(["clone", "--quiet", "--mirror", url]).arg(&mirror))?;
        }
        if !has_commit(&mirror) {
            bail!("{}: commit {commit} is not in {url}", r.name);
        }
    }
    if let Some(tag) = &s.tag {
        let out = Command::new("git").arg("-C").arg(&mirror).args(["rev-parse", "--verify", "--quiet"]).arg(format!("refs/tags/{tag}^{{commit}}")).output().ctx(|| "running git".to_string())?;
        let points_at = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !points_at.eq_ignore_ascii_case(commit) {
            bail!("{}: tag {tag} points at '{points_at}', not the recipe's commit {commit}: the tag was moved upstream, or the recipe is wrong", r.name);
        }
        if !s.keys.is_empty() {
            check_tag_signature(paths, r, s, &mirror, tag)?;
        }
    }
    Ok(mirror)
}

/// Unpacks one fetched source into `into` and returns the folder it created.
pub fn unpack(r: &Recipe, s: &Source, cached: &Path, into: &Path) -> R<PathBuf> {
    fs::create_dir_all(into).ctx(|| format!("creating {}", into.display()))?;
    if s.is_git() {
        let dir = into.join(format!("{}-{}", r.name, r.version));
        let tar = into.join("git-export.tar");
        run(Command::new("git").arg("-C").arg(cached).args(["archive", "--format=tar"]).arg(format!("--prefix={}/", dir.file_name().unwrap().to_string_lossy())).arg("-o").arg(&tar).arg(s.commit.as_deref().unwrap()))?;
        run(Command::new("tar").arg("-xf").arg(&tar).arg("-C").arg(into))?;
        fs::remove_file(&tar).ctx(|| "removing git export".to_string())?;
        return Ok(dir);
    }
    let name = s.file_name();
    if !name.contains(".tar") && !name.ends_with(".tgz") && !name.ends_with(".zip") {
        // A single file (a font, say), not an archive: copied as it is.
        let dir = into.join(format!("{}-{}", r.name, r.version));
        fs::create_dir_all(&dir).ctx(|| format!("creating {}", dir.display()))?;
        fs::copy(cached, dir.join(&name)).ctx(|| format!("copying {name}"))?;
        return Ok(dir);
    }
    let before: Vec<_> = list_dir(into)?;
    // GNU tar can't read zip files (fonts are often released as zips); bsdtar can.
    let tar = if cached.extension().is_some_and(|e| e == "zip") { "bsdtar" } else { "tar" };
    run(Command::new(tar).arg("-xf").arg(cached).arg("-C").arg(into).arg("--no-same-owner"))?;
    let new: Vec<PathBuf> = list_dir(into)?.into_iter().filter(|p| !before.contains(p)).collect();
    match new.as_slice() {
        [one] if one.is_dir() => Ok(one.clone()),
        _ => Ok(into.to_path_buf()),
    }
}

fn list_dir(dir: &Path) -> R<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).ctx(|| format!("listing {}", dir.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    v.sort();
    Ok(v)
}
