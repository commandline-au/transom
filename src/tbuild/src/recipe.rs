//! Recipes: `recipes/<name>/recipe.ini` plus any patch files beside it.
//! The format is described in docs/recipes.md.

use crate::util::{bail, sha256_bytes, walk, Ctx, Paths, R};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use transom_ini::{Document, Section};

#[derive(Debug, Clone)]
pub struct Source {
    /// "main" for [source], otherwise the part after "source." in the section name.
    pub id: String,
    pub url: String,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
    /// For git sources (`url = git+https://...`), the commit to build, and
    /// optionally the tag that must point at it.
    pub commit: Option<String>,
    pub tag: Option<String>,
    /// Detached PGP signature checked on first download, and the key
    /// fingerprints allowed to have made it (files in recipes/keys/).
    pub signature: Option<String>,
    pub keys: Vec<String>,
    /// The signature covers the uncompressed file (as kernel.org signs .tar, not .tar.xz).
    pub signed_uncompressed: bool,
}

/// A source published with the package's own (`tbuild sources`) but never
/// downloaded for building: the corresponding source of a ready-made binary
/// the recipe uses (Chromium's, for the CEF build Jalousie ships).
#[derive(Debug, Clone)]
pub struct Published {
    /// Downloaded and checked like any source (its id: "published.<id>").
    pub source: Source,
    /// Its licence, for SOURCES.txt.
    pub licence: String,
    /// Why it is published, for the package's README.
    pub note: String,
    /// The published file's name (`file`; else the downloaded file's).
    pub file: String,
}

impl Source {
    pub fn is_git(&self) -> bool {
        self.url.starts_with("git+")
    }

    /// File name in the source cache.
    pub fn file_name(&self) -> String {
        let tail = self.url.rsplit('/').next().unwrap_or("source");
        let tail = tail.split(['?', '#']).next().unwrap_or(tail);
        tail.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Autotools,
    Meson,
    Cmake,
    Make,
    Custom,
}

#[derive(Debug, Clone, Default)]
pub struct Split {
    pub dev: Vec<String>,
    pub doc: Vec<String>,
    pub lang: Vec<String>,
    pub drop: Vec<String>,
    /// Patterns kept in the runtime package even though a dev/doc rule matches.
    pub keep: Vec<String>,
    /// Files allowed to keep setuid/setgid bits.
    pub setuid: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Recipe {
    pub name: String,
    pub version: String,
    pub release: u32,
    pub summary: String,
    pub licence: String,
    pub homepage: String,
    /// The Arch Linux package we track, and the Arch release this recipe follows.
    pub arch: Option<(String, String)>,
    pub sources: Vec<Source>,
    /// Sources published, not built from ([published.<id>]).
    pub published: Vec<Published>,
    /// Paths in this repository used as the source (Transom's own programs).
    pub local: Vec<String>,
    pub patches: Vec<String>,
    pub tools: Vec<String>,
    pub build_deps: Vec<String>,
    pub run_deps: Vec<String>,
    pub style: Style,
    pub configure: String,
    pub prepare: Option<String>,
    pub script: Option<String>,
    pub post_install: Option<String>,
    pub check: Option<String>,
    pub out_of_tree: bool,
    pub strip: bool,
    pub jobs: Option<u32>,
    pub flags: BTreeMap<String, String>,
    pub split: Split,
    pub dir: PathBuf,
}

const FLAG_KEYS: [&str; 4] = ["cflags", "cxxflags", "ldflags", "rustflags"];

fn check_keys(section: &Section, allowed: &[&str]) -> R<()> {
    for e in section.entries() {
        if !allowed.iter().any(|a| a.eq_ignore_ascii_case(&e.key)) {
            return Err(e.error(format!("unknown setting '{}' in [{}] (expected one of: {})", e.key, section.name, allowed.join(", "))).to_string());
        }
    }
    Ok(())
}

fn opt(section: Option<&Section>, key: &str) -> Option<String> {
    section.and_then(|s| s.value(key)).filter(|v| !v.is_empty()).map(str::to_string)
}

fn list(section: Option<&Section>, key: &str) -> Vec<String> {
    section.and_then(|s| s.get(key)).map(|e| e.as_list()).unwrap_or_default()
}

/// Replaces ${name} and ${version} in URLs.
fn expand(text: &str, name: &str, version: &str) -> String {
    text.replace("${name}", name).replace("${version}", version)
}

pub fn load_defaults(paths: &Paths) -> R<Document> {
    Document::load(&paths.recipes().join("defaults.ini")).map_err(|e| e.to_string())
}

pub fn all_names(paths: &Paths) -> R<Vec<String>> {
    let mut names = Vec::new();
    let extra = paths.extra.iter().map(|x| x.join("recipes")).filter(|d| d.is_dir());
    let mut all = Vec::new();
    for d in std::iter::once(paths.recipes()).chain(extra) {
        all.extend(fs::read_dir(d).ctx(|| "listing recipes".to_string())?);
    }
    for e in all {
        let e = e.ctx(|| "listing recipes".to_string())?;
        if e.path().join("recipe.ini").is_file() {
            names.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
}

pub fn load(paths: &Paths, name: &str) -> R<Recipe> {
    let dir = paths.at(PathBuf::from("recipes").join(name));
    let file = dir.join("recipe.ini");
    if !file.is_file() {
        bail!("no recipe called '{name}' (expected {})", file.display());
    }
    let doc = Document::load(&file).map_err(|e| e.to_string())?;
    let defaults = load_defaults(paths)?;

    for s in doc.sections() {
        let known = ["package", "source", "depends", "build", "flags", "split"];
        let lower = s.name.to_ascii_lowercase();
        if !known.iter().any(|k| k.eq_ignore_ascii_case(&s.name)) && !lower.starts_with("source.") && !lower.starts_with("published.") {
            return Err(s.error(format!("unknown section [{}] (expected: {}, [source.<id>] or [published.<id>])", s.name, known.join(", "))).to_string());
        }
    }

    let pkg = doc.section("package").ok_or_else(|| format!("{}: needs a [package] section", file.display()))?;
    check_keys(pkg, &["name", "version", "release", "summary", "licence", "homepage", "arch", "arch_version"])?;
    let rname = pkg.require("name").map_err(|e| e.to_string())?;
    if rname.value != name {
        return Err(rname.error(format!("name '{}' must match the folder name '{name}'", rname.value)).to_string());
    }
    let version = pkg.require("version").map_err(|e| e.to_string())?.value.clone();
    let release = match pkg.get("release") {
        Some(e) => u32::try_from(e.as_int().map_err(|e| e.to_string())?).map_err(|_| e.error("release must be 1 or more").to_string())?,
        None => 1,
    };
    let arch = match (opt(Some(pkg), "arch"), opt(Some(pkg), "arch_version")) {
        (Some(a), Some(v)) if a != "none" => Some((a, v)),
        (Some(a), None) if a != "none" => return Err(pkg.error(format!("[package] arch = {a} also needs arch_version (the Arch release we follow)")).to_string()),
        (None, Some(_)) => return Err(pkg.error("[package] arch_version needs arch (the Arch package name)").to_string()),
        _ => None,
    };

    let mut published = Vec::new();
    for s in doc.sections() {
        let Some(id) = s.name.to_ascii_lowercase().strip_prefix("published.").map(str::to_string) else { continue };
        check_keys(s, &["url", "sha256", "sha512", "licence", "note", "file"])?;
        let url = expand(&s.require("url").map_err(|e| e.to_string())?.value, name, &version);
        if url.starts_with("git+") {
            return Err(s.error("a published source is a file to download (a git source needs [source.<id>])").to_string());
        }
        let licence = s.require("licence").map_err(|e| e.to_string())?.value.clone();
        let note = opt(Some(s), "note").unwrap_or_default();
        let source = Source { id: format!("published.{id}"), url, sha256: opt(Some(s), "sha256"), sha512: opt(Some(s), "sha512"), commit: None, tag: None, signature: None, keys: Vec::new(), signed_uncompressed: false };
        let file = opt(Some(s), "file").unwrap_or_else(|| source.file_name());
        if file.contains('/') || file.starts_with('.') {
            return Err(s.error(format!("file = {file}: a plain file name")).to_string());
        }
        published.push(Published { source, licence, note, file });
    }

    let mut sources = Vec::new();
    let mut patches = Vec::new();
    let mut local = Vec::new();
    for s in doc.sections() {
        let lower = s.name.to_ascii_lowercase();
        const SOURCE_KEYS: [&str; 10] = ["url", "sha256", "sha512", "commit", "tag", "signature", "keys", "signed", "patches", "local"];
        let id = if lower == "source" {
            check_keys(s, &SOURCE_KEYS)?;
            patches = list(Some(s), "patches");
            local = list(Some(s), "local");
            "main".to_string()
        } else if let Some(id) = lower.strip_prefix("source.") {
            check_keys(s, &SOURCE_KEYS[..8])?;
            id.to_string()
        } else {
            continue;
        };
        if s.get("url").is_none() && id == "main" && s.entries().iter().all(|e| ["patches", "local"].iter().any(|k| e.key.eq_ignore_ascii_case(k))) {
            // Sources from this repository, or no sources at all (files in the recipe folder).
            continue;
        }
        let url = expand(&s.require("url").map_err(|e| e.to_string())?.value, name, &version);
        let signed_uncompressed = match opt(Some(s), "signed").as_deref() {
            None | Some("file") => false,
            Some("uncompressed") => true,
            Some(other) => return Err(s.get("signed").unwrap().error(format!("signed = {other}: expected 'file' or 'uncompressed'")).to_string()),
        };
        let src = Source {
            id,
            url,
            sha256: opt(Some(s), "sha256"),
            sha512: opt(Some(s), "sha512"),
            commit: opt(Some(s), "commit"),
            tag: opt(Some(s), "tag").map(|t| expand(&t, name, &version)),
            signature: opt(Some(s), "signature").map(|u| expand(&u, name, &version)),
            keys: list(Some(s), "keys").iter().map(|k| k.replace(' ', "").to_ascii_uppercase()).collect(),
            signed_uncompressed,
        };
        if src.is_git() && src.commit.is_none() {
            return Err(s.error("git sources need 'commit = <full commit id>' so the source can't change under us").to_string());
        }
        if !src.keys.is_empty() && src.signature.is_none() && src.tag.is_none() {
            return Err(s.error("'keys' needs 'signature' (a detached signature url) or, for git, a signed 'tag'").to_string());
        }
        if src.signature.is_some() && src.keys.is_empty() {
            return Err(s.error("'signature' needs 'keys' (fingerprints of the allowed signing keys)").to_string());
        }
        if src.id == "main" {
            sources.insert(0, src);
        } else {
            sources.push(src);
        }
    }
    // Extra sources go with a main one, or with this repository's own files
    // (`local`, such as Windows test programs built with a downloaded SDK).
    if sources.iter().any(|s| s.id != "main") && sources.first().is_none_or(|s| s.id != "main") && local.is_empty() {
        bail!("{}: has [source.<id>] sections but no main [source] url or local files", file.display());
    }
    for l in &local {
        if l.contains("..") || l.starts_with('/') || !paths.at(l).exists() {
            bail!("{}: local source '{l}' must be an existing path inside the repository", file.display());
        }
    }
    for p in &patches {
        if !dir.join(p).is_file() {
            bail!("{}: patch '{p}' listed in [source] is not in {}", file.display(), dir.display());
        }
    }

    let deps = doc.section("depends");
    if let Some(d) = deps {
        check_keys(d, &["tools", "build", "run"])?;
    }

    let build = doc.section("build");
    if let Some(b) = build {
        check_keys(b, &["style", "configure", "prepare", "script", "post_install", "check", "out_of_tree", "strip", "jobs"])?;
    }
    let style = match opt(build, "style").as_deref() {
        Some("autotools") | None => Style::Autotools,
        Some("meson") => Style::Meson,
        Some("cmake") => Style::Cmake,
        Some("make") => Style::Make,
        Some("custom") => Style::Custom,
        Some(other) => return Err(build.unwrap().get("style").unwrap().error(format!("style '{other}' unknown (autotools, meson, cmake, make or custom)")).to_string()),
    };
    let script = opt(build, "script");
    if style == Style::Custom && script.is_none() {
        return Err(build.map_or_else(|| pkg.error("style = custom needs [build] script"), |b| b.error("style = custom needs a 'script'")).to_string());
    }
    let flag = |key: &str, default: bool| -> R<bool> {
        match build.and_then(|b| b.get(key)) {
            Some(e) => e.as_bool().map_err(|e| e.to_string()),
            None => Ok(default),
        }
    };
    let jobs = match build.and_then(|b| b.get("jobs")) {
        Some(e) => Some(e.as_int().map_err(|e| e.to_string())?.max(1) as u32),
        None => None,
    };

    let mut flags = BTreeMap::new();
    let dflags = defaults.section("flags");
    let rflags = doc.section("flags");
    if let Some(f) = rflags {
        let mut allowed: Vec<String> = FLAG_KEYS.iter().map(|k| k.to_string()).collect();
        allowed.extend(FLAG_KEYS.iter().map(|k| format!("{k}_extra")));
        check_keys(f, &allowed.iter().map(String::as_str).collect::<Vec<_>>())?;
    }
    for key in FLAG_KEYS {
        let mut value = opt(rflags, key).or_else(|| opt(dflags, key)).unwrap_or_default();
        if let Some(extra) = opt(rflags, &format!("{key}_extra")) {
            value = format!("{value} {extra}").trim().to_string();
        }
        flags.insert(key.to_string(), value);
    }

    let dsplit = defaults.section("split");
    let rsplit = doc.section("split");
    if let Some(s) = rsplit {
        check_keys(s, &["dev", "doc", "lang", "drop", "keep", "setuid"])?;
    }
    let both = |key: &str| {
        let mut v = list(dsplit, key);
        v.extend(list(rsplit, key));
        v
    };
    let split = Split { dev: both("dev"), doc: both("doc"), lang: both("lang"), drop: both("drop"), keep: list(rsplit, "keep"), setuid: list(rsplit, "setuid") };

    let one_line = |s: Option<String>| s.map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();

    Ok(Recipe {
        name: name.to_string(),
        version,
        release,
        summary: opt(Some(pkg), "summary").unwrap_or_default(),
        licence: opt(Some(pkg), "licence").unwrap_or_default(),
        homepage: opt(Some(pkg), "homepage").unwrap_or_default(),
        arch,
        sources,
        published,
        local,
        patches,
        tools: list(deps, "tools"),
        build_deps: list(deps, "build"),
        run_deps: list(deps, "run"),
        style,
        configure: one_line(opt(build, "configure")),
        prepare: opt(build, "prepare"),
        script,
        post_install: opt(build, "post_install"),
        check: opt(build, "check"),
        out_of_tree: flag("out_of_tree", false)?,
        strip: flag("strip", true)?,
        jobs,
        flags,
        split,
        dir,
    })
}

impl Recipe {
    pub fn full_version(&self) -> String {
        format!("{}-{}", self.version, self.release)
    }

    /// Hash of everything that decides what this recipe builds: its folder,
    /// the shared defaults, and the build container snapshot. Dependencies'
    /// keys are mixed in by the caller.
    pub fn own_key(&self, paths: &Paths, snapshot: &str) -> R<String> {
        let mut data = Vec::new();
        data.extend_from_slice(b"snapshot\0");
        data.extend_from_slice(snapshot.as_bytes());
        data.extend_from_slice(b"\0defaults\0");
        data.extend(fs::read(paths.recipes().join("defaults.ini")).ctx(|| "reading defaults.ini".to_string())?);
        let mut files: Vec<(String, PathBuf)> = walk(&self.dir)?.into_iter().map(|rel| (format!("recipe/{}", rel.display()), self.dir.join(rel))).collect();
        for l in &self.local {
            let base = paths.at(l);
            if base.is_file() {
                files.push((format!("local/{l}"), base));
            } else {
                files.extend(walk(&base)?.into_iter().map(|rel| (format!("local/{l}/{}", rel.display()), base.join(rel))));
            }
        }
        for (name, path) in files {
            data.extend_from_slice(b"\0file\0");
            data.extend_from_slice(name.as_bytes());
            data.push(0);
            data.extend(fs::read(&path).ctx(|| format!("reading {}", path.display()))?);
        }
        Ok(sha256_bytes(&data))
    }
}

/// Recipes needed to build `name`: its build and run dependencies, and their
/// run dependencies in turn.
pub fn build_closure(paths: &Paths, r: &Recipe) -> R<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for d in r.build_deps.iter().chain(&r.run_deps) {
        add_runtime(paths, d, &mut out)?;
    }
    Ok(out)
}

/// `name` and everything it needs at run time.
pub fn runtime_closure(paths: &Paths, r: &Recipe) -> R<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for d in &r.run_deps {
        add_runtime(paths, d, &mut out)?;
    }
    Ok(out)
}

fn add_runtime(paths: &Paths, name: &str, out: &mut BTreeSet<String>) -> R<()> {
    if out.insert(name.to_string()) {
        let r = load(paths, name)?;
        for d in &r.run_deps {
            add_runtime(paths, d, out)?;
        }
    }
    Ok(())
}

/// Build order for the given recipes: every dependency before its users.
pub fn order(paths: &Paths, wanted: &[String]) -> R<Vec<String>> {
    let mut done = Vec::new();
    let mut visiting = Vec::new();
    fn visit(paths: &Paths, name: &str, done: &mut Vec<String>, visiting: &mut Vec<String>) -> R<()> {
        if done.iter().any(|d| d == name) {
            return Ok(());
        }
        if let Some(pos) = visiting.iter().position(|v| v == name) {
            let mut cycle = visiting[pos..].to_vec();
            cycle.push(name.to_string());
            bail!("dependency loop: {}", cycle.join(" -> "));
        }
        visiting.push(name.to_string());
        let r = load(paths, name)?;
        for d in r.build_deps.iter().chain(&r.run_deps) {
            visit(paths, d, done, visiting)?;
        }
        visiting.pop();
        done.push(name.to_string());
        Ok(())
    }
    for w in wanted {
        visit(paths, w, &mut done, &mut visiting)?;
    }
    Ok(done)
}
