//! The first-run check and trial mode (docs/security.md): before a Windows
//! program runs for the first time, and whenever its file has changed, who
//! signed it and whether it is on the known-bad list; a program that isn't
//! validly signed runs in trial mode (only its own folder), a known
//! harmful one not at all.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use transom_config::Security;
use transom_trust::{Check, Mode, Policy, lists, store::Store};

/// What was found last time, kept beside the bottle (a portable program's
/// `portable.ini`, an installed program's `check.ini` in the person's
/// layer), so an unchanged file isn't hashed again at every start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub file: String,
    pub size: u64,
    pub mtime: i64,
    pub inode: u64,
    pub sha256: String,
    /// signed, unsigned or invalid.
    pub result: String,
    pub detail: String,
    /// The person trusts it (portable programs only).
    pub trusted: bool,
    /// The mode it ran in last time.
    pub mode: String,
    /// Its signature made it run normally under the settings in `policy`.
    pub signed_ok: bool,
    /// The settings the check was made under (`[security]`'s publishers).
    pub policy: String,
}

pub fn read_state(path: &Path) -> State {
    let Ok(doc) = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| transom_config::transom_ini::Document::parse(&t, &path.to_string_lossy()).map_err(|e| e.to_string())) else {
        return State::default();
    };
    let g = |s: &str, k: &str| doc.value(s, k).unwrap_or("").trim().to_string();
    State {
        file: g("check", "file"),
        size: g("check", "size").parse().unwrap_or(0),
        mtime: g("check", "mtime").parse().unwrap_or(0),
        inode: g("check", "inode").parse().unwrap_or(0),
        sha256: g("check", "sha256"),
        result: g("check", "result"),
        detail: g("check", "detail"),
        trusted: matches!(g("trust", "trusted").to_ascii_lowercase().as_str(), "yes" | "true" | "1" | "on"),
        mode: g("check", "mode"),
        signed_ok: g("check", "signed_ok") == "yes",
        policy: g("check", "policy"),
    }
}

/// Writes the state, keeping a portable program's `[portable]` lines.
pub fn write_state(path: &Path, s: &State, head: &str) {
    let one = |v: &str| v.replace(['\n', '\r'], " ");
    let text = format!(
        "{head}[check]\n; What the first-run check found (docs/security.md).\nfile = {}\nsize = {}\nmtime = {}\ninode = {}\nsha256 = {}\nresult = {}\ndetail = {}\nmode = {}\nsigned_ok = {}\npolicy = {}\n\n[trust]\n; yes: you trust this program (it runs with its usual permissions).\ntrusted = {}\n",
        one(&s.file),
        s.size,
        s.mtime,
        s.inode,
        s.sha256,
        s.result,
        one(&s.detail),
        s.mode,
        if s.signed_ok { "yes" } else { "no" },
        one(&s.policy),
        if s.trusted { "yes" } else { "no" }
    );
    let tmp = path.with_extension("ini.new");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

pub fn store(sec: &Security) -> Store {
    Store::system(&sec.pinned())
}

pub fn policy(sec: &Security) -> Policy {
    Policy { listed_only: sec.listed_only, publishers: sec.publisher_names() }
}

fn identity(file: &Path) -> Option<(u64, i64, u64)> {
    let m = std::fs::metadata(file).ok()?;
    Some((m.len(), m.mtime(), m.ino()))
}

fn hash_bytes(hex: &str) -> Option<[u8; 32]> {
    let b = transom_trust::x509::unhex(hex)?;
    b.try_into().ok()
}

/// The decision for one program file.
pub struct Decision {
    pub mode: Mode,
    /// The check in words.
    pub detail: String,
    /// Changed since last time from normal to trial (its new file isn't
    /// validly signed): the person is told.
    pub demoted: bool,
    /// First time in trial mode for this file: the person is told.
    pub first_trial: bool,
    pub sha256: String,
}

/// Checks `file` (again only if it changed since `state`), then decides.
/// `trusted`: the person or an administrator trusts this bottle.
pub fn decide(file: &Path, state: &mut State, trusted: bool, sec: &Security) -> Result<Decision, String> {
    let id = identity(file).ok_or_else(|| format!("{} can't be read", file.display()))?;
    let key = format!("{}|{}", if sec.listed_only { "listed" } else { "normal" }, sec.trusted_publishers.join(","));
    let same_file = state.file == file.to_string_lossy() && (state.size, state.mtime, state.inode) == id;
    let unchanged = same_file && !state.sha256.is_empty() && !state.result.is_empty() && state.policy == key;
    let before = state.mode.clone();
    let (sha, known_bad, allowed, sig_ok, detail) = if unchanged {
        let h = hash_bytes(&state.sha256).unwrap_or([0; 32]);
        // The list may have grown since: looked up again (a moment).
        let bad = lists::listed(&lists::hashes_path(Path::new(lists::DIR)), &h);
        let allowed = bad && lists::allowed(Path::new(lists::ALLOWED), &h);
        (state.sha256.clone(), bad, allowed, state.signed_ok, state.detail.clone())
    } else {
        let c: Check = transom_trust::check_program(file, &store(sec), Path::new(lists::DIR), Path::new(lists::ALLOWED))?;
        let mode = policy(sec).mode(&Check { known_bad: false, ..c.clone() });
        state.file = file.to_string_lossy().into_owned();
        (state.size, state.mtime, state.inode) = id;
        state.sha256 = c.sha256_hex();
        state.result = c.signature.word().to_string();
        state.detail = Check { known_bad: false, ..c.clone() }.describe();
        state.signed_ok = mode == Mode::Normal;
        state.policy = key;
        (c.sha256_hex(), c.known_bad, c.allowed, mode == Mode::Normal, state.detail.clone())
    };
    // A program that ran in trial mode stays there until the person trusts
    // it, even if its file later checks out: it could have put a signed
    // program beside a harmful library of its own in its folder (its own
    // folder is writable to it), which the signed one would load.
    let stays_trial = before == "trial" && !same_file;
    let mode = if known_bad && !allowed {
        Mode::Refused
    } else if trusted || (sig_ok && !stays_trial) {
        Mode::Normal
    } else {
        Mode::Trial
    };
    state.mode = match mode {
        Mode::Normal if trusted && !sig_ok => "trusted",
        Mode::Normal => "normal",
        Mode::Trial => "trial",
        Mode::Refused => "refused",
    }
    .to_string();
    Ok(Decision { mode, detail: if known_bad && !allowed { "on the list of known harmful programs".into() } else { detail }, demoted: before == "normal" && mode == Mode::Trial, first_trial: mode == Mode::Trial && before != "trial", sha256: sha })
}

/// The refusal for a known harmful program.
pub fn refusal(file: &Path, sha256: &str) -> String {
    format!(
        "{} is on the list of known harmful programs (SHA-256 {sha256}), so it wasn't started. If you're sure it is safe, an administrator can allow it: transom admin security allow '{}'",
        file.file_name().unwrap_or_default().to_string_lossy(),
        file.display()
    )
}

/// Tells the person (a notification; and the terminal, if any).
pub fn tell(summary: &str, body: &str) {
    eprintln!("transom-bottle: {summary}: {body}");
    if std::env::var_os("TRANSOM_BOTTLE_QUIET").is_none() || unsafe { libc::isatty(2) } == 0 {
        let _ = std::process::Command::new("transom-notify").args(["--app", "Security", summary, body]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    }
}

/// What the person is told about a decision (nothing for a normal one).
pub fn announce(name: &str, d: &Decision, how_to_trust: &str) {
    if d.demoted {
        tell(&format!("{name} now runs in trial mode"), &format!("Its program file has changed; the first-run check: {}. It can't see your folders or other drives until you trust it ({how_to_trust}).", d.detail));
    } else if d.first_trial {
        // The tip (R13), the first time: what trial mode means, calmly.
        let tip = if transom_config::tips::should_show("trial") {
            transom_config::tips::dismiss("trial");
            " Tip: trial mode is how Transom runs a program it can't vouch for (unsigned): safe to try, as it can't see or change your files; it works normally once trusted."
        } else {
            ""
        };
        tell(&format!("{name} runs in trial mode"), &format!("The first-run check: {}. So it can't see your folders or other drives. If you trust it: {how_to_trust}.{tip}", d.detail));
    }
}

/// A portable program's state file.
pub fn portable_state(layer: &Path) -> PathBuf {
    layer.join("portable.ini")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_are_kept_until_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("transom-trust-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("tool.exe");
        // An unsigned program (just a PE header).
        let mut pe = vec![0u8; 512];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x40;
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x58..0x5a].copy_from_slice(&0x20bu16.to_le_bytes());
        std::fs::write(&exe, &pe).unwrap();
        let sec = transom_config::security();
        let mut st = State::default();
        let d = decide(&exe, &mut st, false, &sec).unwrap();
        assert_eq!(d.mode, Mode::Trial);
        assert!(d.first_trial && !d.demoted);
        let f = dir.join("portable.ini");
        write_state(&f, &st, "[portable]\nexe = x\n\n");
        let mut again = read_state(&f);
        assert_eq!(again, st);
        let d = decide(&exe, &mut again, false, &sec).unwrap();
        assert!(d.mode == Mode::Trial && !d.first_trial, "the same file: no second notice");
        let d = decide(&exe, &mut again, true, &sec).unwrap();
        assert_eq!(d.mode, Mode::Normal);
        assert_eq!(again.mode, "trusted");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
