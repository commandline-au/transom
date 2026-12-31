//! Small helpers shared by the tbuild commands.

use sha2::{Digest, Sha256, Sha512};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub type R<T> = Result<T, String>;

macro_rules! bail {
    ($($arg:tt)*) => { return Err(format!($($arg)*)) };
}
pub(crate) use bail;

/// Adds context to an error, e.g. `fs::read(p).ctx(|| format!("reading {p}"))`.
pub trait Ctx<T> {
    fn ctx<F: FnOnce() -> String>(self, what: F) -> R<T>;
}

impl<T, E: std::fmt::Display> Ctx<T> for Result<T, E> {
    fn ctx<F: FnOnce() -> String>(self, what: F) -> R<T> {
        self.map_err(|e| format!("{}: {e}", what()))
    }
}

/// Where everything lives. Inside the container the repo is /src and the work
/// area is /work (see tools/tb); both can be moved with environment variables.
pub struct Paths {
    pub repo: PathBuf,
    /// A second folder of recipes, images and local files (TRANSOM_EXTRA), for
    /// a project built on Transom but kept apart from it.
    pub extra: Option<PathBuf>,
    pub work: PathBuf,
}

impl Paths {
    pub fn from_env() -> Paths {
        let var = |k: &str, d: &str| PathBuf::from(std::env::var(k).unwrap_or_else(|_| d.to_string()));
        Paths { repo: var("TRANSOM_SRC", "/src"), extra: std::env::var_os("TRANSOM_EXTRA").filter(|v| !v.is_empty()).map(PathBuf::from), work: var("TRANSOM_WORK", "/work") }
    }
    /// A file or folder of the repository, or of the extra folder when only
    /// that has it (so it can add to Transom's, never replace them).
    pub fn at(&self, rel: impl AsRef<Path>) -> PathBuf {
        let here = self.repo.join(&rel);
        match &self.extra {
            Some(x) if !here.exists() && x.join(&rel).exists() => x.join(&rel),
            _ => here,
        }
    }
    pub fn recipes(&self) -> PathBuf {
        self.repo.join("recipes")
    }
    pub fn sources(&self) -> PathBuf {
        self.work.join("cache/sources")
    }
    pub fn git_cache(&self) -> PathBuf {
        self.work.join("cache/git")
    }
    pub fn pacman_cache(&self) -> PathBuf {
        self.work.join("cache/pacman")
    }
    pub fn build(&self, name: &str) -> PathBuf {
        self.work.join("build").join(name)
    }
    pub fn pkgs(&self, name: &str) -> PathBuf {
        self.work.join("pkgs").join(name)
    }
}

/// Runs a command with inherited output; fails if it doesn't exit 0.
pub fn run(cmd: &mut Command) -> R<()> {
    let status = cmd.status().ctx(|| format!("starting {:?}", cmd.get_program()))?;
    if !status.success() {
        bail!("command failed ({status}): {}", describe(cmd));
    }
    Ok(())
}

/// Runs a command and returns its standard output.
pub fn output(cmd: &mut Command) -> R<String> {
    let out = cmd.output().ctx(|| format!("starting {:?}", cmd.get_program()))?;
    if !out.status.success() {
        bail!("command failed ({}): {}\n{}", out.status, describe(cmd), String::from_utf8_lossy(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn describe(cmd: &Command) -> String {
    let mut s = cmd.get_program().to_string_lossy().into_owned();
    for a in cmd.get_args() {
        s.push(' ');
        s.push_str(&a.to_string_lossy());
    }
    s
}

pub fn hash_file<D: Digest>(path: &Path) -> R<String> {
    let mut f = fs::File::open(path).ctx(|| format!("opening {}", path.display()))?;
    let mut h = D::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ctx(|| format!("reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn sha256_file(path: &Path) -> R<String> {
    hash_file::<Sha256>(path)
}

pub fn sha512_file(path: &Path) -> R<String> {
    hash_file::<Sha512>(path)
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Every file and symlink under `root`, as sorted paths relative to it.
pub fn walk(root: &Path) -> R<Vec<PathBuf>> {
    let mut out = Vec::new();
    fn go(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> R<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .ctx(|| format!("listing {}", dir.display()))?
            .collect::<Result<_, _>>()
            .ctx(|| format!("listing {}", dir.display()))?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let path = e.path();
            let ft = e.file_type().ctx(|| format!("inspecting {}", path.display()))?;
            if ft.is_dir() {
                go(root, &path, out)?;
            } else {
                out.push(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
        Ok(())
    }
    if root.exists() {
        go(root, root, &mut out)?;
    }
    Ok(out)
}

/// Removes empty directories below (not including) `root`.
pub fn prune_empty_dirs(root: &Path) -> R<()> {
    fn go(dir: &Path) -> R<bool> {
        let mut empty = true;
        for e in fs::read_dir(dir).ctx(|| format!("listing {}", dir.display()))? {
            let e = e.ctx(|| format!("listing {}", dir.display()))?;
            let ft = e.file_type().ctx(|| "inspecting".to_string())?;
            if ft.is_dir() && go(&e.path())? {
                fs::remove_dir(e.path()).ctx(|| format!("removing {}", e.path().display()))?;
            } else {
                empty = false;
            }
        }
        Ok(empty)
    }
    if root.exists() {
        go(root)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extra_folder_adds_but_never_replaces() {
        let t = std::env::temp_dir().join(format!("tbuild-extra-{}", std::process::id()));
        for d in ["repo/recipes/a", "extra/recipes/a", "extra/recipes/b"] {
            fs::create_dir_all(t.join(d)).unwrap();
        }
        let p = Paths { repo: t.join("repo"), extra: Some(t.join("extra")), work: t.clone() };
        assert_eq!(p.at("recipes/a"), t.join("repo/recipes/a"));
        assert_eq!(p.at("recipes/b"), t.join("extra/recipes/b"));
        assert_eq!(p.at("recipes/c"), t.join("repo/recipes/c"));
        fs::remove_dir_all(&t).unwrap();
    }
}
