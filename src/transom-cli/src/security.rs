//! `transom security` (docs/security.md): what the security layers are
//! doing, and the list service that downloads the lists of known harmful
//! programs and dangerous sites (nothing about the person is sent).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use transom_config::Config;

/// Where the lists are (readable by everyone, written by the list service).
pub const LISTS: &str = "/config/security/lists";
/// The dangerous sites: domains, sorted, one per line (Jalousie looks
/// them up by halving the file).
pub const SITES: &str = "dangerous-sites.txt";
/// Where each list came from and when.
pub const INFO: &str = "lists.ini";

/// A list Transom downloads.
pub struct Source {
    pub name: &'static str,
    pub title: &'static str,
    pub url: String,
    /// What it holds.
    pub kind: Kind,
    pub licence: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Domains, one per line (`#` comments).
    Domains,
    /// abuse.ch's URLhaus CSV: the hosts of the URLs in it.
    UrlCsv,
    /// SHA-256 hashes (MalwareBazaar's CSV).
    Hashes,
}

pub fn sources(key: Option<&str>) -> Vec<Source> {
    let mut v = vec![
        Source { name: "phishing-army", title: "Phishing Army (phishing sites)", url: "https://phishing.army/download/phishing_army_blocklist.txt".into(), kind: Kind::Domains, licence: "Phishing Army: no added restriction on use" },
        Source { name: "hagezi-tif", title: "HaGeZi Threat Intelligence Feeds (malware, phishing and scam sites)", url: "https://cdn.jsdelivr.net/gh/hagezi/dns-blocklists@latest/wildcard/tif.medium-onlydomains.txt".into(), kind: Kind::Domains, licence: "GPL-3.0" },
    ];
    if let Some(k) = key {
        v.push(Source { name: "urlhaus", title: "URLhaus (malware download sites)", url: format!("https://urlhaus-api.abuse.ch/v2/files/exports/{k}/recent.csv"), kind: Kind::UrlCsv, licence: "abuse.ch terms of use (not-for-profit, with a key)" });
        v.push(Source { name: "malwarebazaar", title: "MalwareBazaar (known harmful programs)", url: format!("https://mb-api.abuse.ch/v2/files/exports/{k}/recent.csv"), kind: Kind::Hashes, licence: "abuse.ch terms of use (not-for-profit, with a key)" });
    }
    v
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// `[source.NAME] updated`, `count` ... from lists.ini.
fn info(dir: &Path) -> transom_config::transom_ini::Document {
    let p = dir.join(INFO);
    std::fs::read_to_string(&p).ok().and_then(|t| transom_config::transom_ini::Document::parse(&t, &p.to_string_lossy()).ok()).unwrap_or_else(|| transom_config::transom_ini::Document::parse("", "lists.ini").unwrap())
}

fn load() -> Result<Config, String> {
    Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).map(|l| l.config).map_err(|e| e.to_string())
}

/// SHA-256 of a file and its name, for `transom admin security allow`.
pub fn hash_of(file: &str) -> Result<(String, String), String> {
    let p = transom_config::drives::from_windows(file, &transom_config::drives::list()).unwrap_or_else(|| PathBuf::from(file));
    let mut f = std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let h = transom_trust::pe::sha256(&mut f).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok((transom_trust::x509::hex(&h), p.file_name().unwrap_or_default().to_string_lossy().into_owned()))
}

/// Downloads `url` to `to` with curl (https only, a time limit).
fn fetch(url: &str, to: &Path) -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/curl")
        .args(["-fsSL", "--proto", "=https", "--retry", "3", "--retry-delay", "20", "--max-time", "600", "--max-filesize", "200000000", "-o"])
        .arg(to)
        .arg(url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        // The key in an abuse.ch address isn't written to the log.
        return Err(why.split('/').filter(|w| w.len() < 40).collect::<Vec<_>>().join("/"));
    }
    Ok(())
}

/// Domains from a list's text (comments, `0.0.0.0 ` and `*.` dropped).
pub fn domains(text: &str, out: &mut Vec<String>) {
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with('!') {
            continue;
        }
        let l = l.strip_prefix("0.0.0.0 ").or_else(|| l.strip_prefix("127.0.0.1 ")).unwrap_or(l).trim();
        let l = l.trim_start_matches("*.").trim_end_matches('.').to_ascii_lowercase();
        if l.contains('.') && l.len() <= 253 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
            out.push(l);
        }
    }
}

/// Hosts of the URLs in a CSV (URLhaus).
pub fn url_hosts(text: &str, out: &mut Vec<String>) {
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        for field in line.split(',') {
            let f = field.trim().trim_matches('"');
            if f.starts_with("http://") || f.starts_with("https://") {
                if let Some(h) = transom_trust::lists::host_of(f) {
                    if !h.chars().all(|c| c.is_ascii_digit() || c == '.') || h.contains('.') {
                        out.push(h);
                    }
                }
                break;
            }
        }
    }
}

/// `transom security update-lists` (and the list service): downloads what
/// is due (or everything, `force`), writes the lists, notes when.
pub fn update_lists(force: bool) -> Result<(), String> {
    let uid = unsafe { libc::getuid() };
    if force && uid != 0 && transom_config::user_name(uid) != "seclists" {
        return Err("the lists are changed only by the list service: in an administrator shell (transom admin shell), transom security update-lists".into());
    }
    let config = load()?;
    let sec = &config.security;
    let dir = Path::new(LISTS);
    let old = info(dir);
    let every = sec.lists_every.as_secs();
    let srcs = sources(sec.abuse_ch_key.as_deref());
    let due = force || srcs.iter().any(|s| old.value(&format!("source.{}", s.name), "updated").and_then(|v| v.trim().parse::<u64>().ok()).is_none_or(|t| now() >= t + every));
    if !due {
        return Ok(());
    }
    let tmp = dir.join(".download");
    let mut sites = Vec::new();
    let mut hashes: Vec<[u8; 32]> = Vec::new();
    let mut notes = String::from("; The lists downloaded to this computer (docs/security.md). Written by the list service.\n");
    let mut failures = Vec::new();
    // The hashes so far are kept: MalwareBazaar's export has only the last
    // two days', so the list grows with each download.
    let hash_file = transom_trust::lists::hashes_path(dir);
    if let Ok(b) = std::fs::read(&hash_file) {
        hashes.extend(b.chunks_exact(32).map(|c| <[u8; 32]>::try_from(c).unwrap()));
    }
    for s in &srcs {
        let sec_name = format!("source.{}", s.name);
        let got = fetch(&s.url, &tmp).and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&tmp);
        let (updated, count) = match got {
            Ok(data) => {
                let text = String::from_utf8_lossy(&data);
                let before = (sites.len(), hashes.len());
                match s.kind {
                    Kind::Domains => domains(&text, &mut sites),
                    Kind::UrlCsv => url_hosts(&text, &mut sites),
                    Kind::Hashes => transom_trust::lists::parse_text(&text, &mut hashes),
                }
                println!("{}: {} entries", s.name, (sites.len() - before.0) + (hashes.len() - before.1));
                (now(), (sites.len() - before.0) + (hashes.len() - before.1))
            }
            Err(e) => {
                eprintln!("{}: not downloaded: {e}", s.name);
                failures.push(s.name);
                // What it had last time stays (for the sites, the file below
                // keeps the previous lists' entries only if every list came).
                (old.value(&sec_name, "updated").and_then(|v| v.trim().parse().ok()).unwrap_or(0), old.value(&sec_name, "count").and_then(|v| v.trim().parse().ok()).unwrap_or(0))
            }
        };
        notes.push_str(&format!("\n[{sec_name}]\ntitle = {}\nkind = {}\nlicence = {}\nupdated = {updated}\ncount = {count}\nlast_try = {}\n", s.title, match s.kind { Kind::Hashes => "programs", _ => "sites" }, s.licence, now()));
    }
    // Keep at most 4 million hashes (128 MB): the newest are at the end.
    if hashes.len() > 4_000_000 {
        hashes.drain(..hashes.len() - 4_000_000);
    }
    if !hashes.is_empty() {
        transom_trust::lists::write(&hash_file, hashes).map_err(|e| format!("{}: {e}", hash_file.display()))?;
    }
    let site_file = dir.join(SITES);
    if !sites.is_empty() {
        if !failures.is_empty() {
            // A list that didn't come this time: its sites from before stay.
            if let Ok(t) = std::fs::read_to_string(&site_file) {
                domains(&t, &mut sites);
            }
        }
        sites.sort_unstable();
        sites.dedup();
        let mut text = String::with_capacity(sites.len() * 24);
        text.push_str("# Dangerous sites (docs/security.md): domains, sorted. Written by the list service.\n");
        for s in &sites {
            text.push_str(s);
            text.push('\n');
        }
        let t = site_file.with_extension("new");
        std::fs::write(&t, text).map_err(|e| e.to_string())?;
        std::fs::rename(&t, &site_file).map_err(|e| e.to_string())?;
    }
    let t = dir.join(INFO).with_extension("new");
    std::fs::write(&t, notes).map_err(|e| e.to_string())?;
    std::fs::rename(&t, dir.join(INFO)).map_err(|e| e.to_string())?;
    if failures.len() == srcs.len() { Err(format!("no list could be downloaded ({})", failures.join(", "))) } else { Ok(()) }
}

/// The list service: ten minutes after start-up, then every hour, downloads
/// what is due while `[security] lists` says so (noticing changed settings).
pub fn lists_service() -> Result<(), String> {
    // Not in the first ten minutes after start-up, when the computer has
    // better things to do (and a short test run downloads nothing).
    // It ends when a setting changes: started again, it can read the new
    // ones (SettingsStamp).
    let stamp = transom_config::SettingsStamp::now();
    if stamp.wait(Duration::from_secs(600)) {
        return Ok(());
    }
    loop {
        if stamp.changed() {
            return Ok(());
        }
        match load() {
            Ok(c) if c.security.downloads_lists(c.desktop.enabled) => {
                if let Err(e) = update_lists(false) {
                    eprintln!("lists: {e}");
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("lists: {e}"),
        }
        if stamp.wait(Duration::from_secs(3600)) {
            return Ok(());
        }
    }
}

fn show_time(t: u64) -> String {
    transom_trust::time::show(t as i64)
}

fn age(t: u64) -> String {
    if t == 0 {
        return "never".into();
    }
    let d = now().saturating_sub(t);
    match d {
        d if d < 120 => "just now".into(),
        d if d < 7200 => format!("{} minutes ago", d / 60),
        d if d < 172_800 => format!("{} hours ago", d / 3600),
        d => format!("{} days ago", d / 86400),
    }
}

/// One line per list: its title, size and age.
pub fn list_lines() -> Vec<String> {
    let doc = info(Path::new(LISTS));
    doc.sections()
        .iter()
        .filter(|s| s.name.starts_with("source."))
        .map(|s| {
            let g = |k: &str| s.value(k).unwrap_or("").trim().to_string();
            format!("{}: {} {}, {}", g("title"), g("count"), g("kind"), age(g("updated").parse().unwrap_or(0)))
        })
        .collect()
}

/// `transom security`.
pub fn show() -> Result<(), String> {
    let config = load()?;
    let sec = &config.security;
    let yn = |b: bool| if b { "on" } else { "off" };
    let store = transom_trust::store::Store::system(&sec.pinned());
    println!("First-run check of Windows programs: {} ({} code-signing roots{}; signed programs: {})", yn(sec.check_programs), store.code_roots.len(), if sec.trusted_publishers.is_empty() { String::new() } else { format!(", trusted publishers: {}", sec.trusted_publishers.join(", ")) }, if sec.listed_only { "only trusted publishers' run normally" } else { "run normally" });
    println!("  Programs in trial mode may use the network: {}", if sec.trial_network { "yes" } else { "no" });
    let lines = list_lines();
    println!("Lists ({}; every {} h):", if sec.downloads_lists(config.desktop.enabled) { "downloaded" } else { "not downloaded on this computer" }, sec.lists_every.as_secs() / 3600);
    if lines.is_empty() {
        println!("  none yet");
    }
    for l in lines {
        println!("  {l}");
    }
    if sec.abuse_ch_key.is_none() {
        println!("  Known harmful programs: no list (it needs an abuse.ch key: [security] abuse_ch_key)");
    }
    // Programs in trial mode: installed ones, and this person's own.
    let mut trial = Vec::new();
    for a in transom_config::bottle::list().into_iter().flatten() {
        match a.trust.mode {
            transom_config::bottle::TrustMode::Trial => trial.push(format!("{} (installed, C:\\Programs\\{}): {}", a.name, a.id, a.trust.detail)),
            _ => {}
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.starts_with("/users")) {
        if let Ok(rd) = std::fs::read_dir(transom_config::bottle::portable_dir(&home)) {
            for e in rd.flatten() {
                let t = std::fs::read_to_string(e.path().join("portable.ini")).unwrap_or_default();
                let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default();
                if get("mode") == "trial" {
                    trial.push(format!("{} (yours, run without installing): {}", get("exe"), get("detail")));
                }
            }
        }
    }
    println!("Programs in trial mode (transom-bottle trust FILE|NAME):");
    if trial.is_empty() {
        println!("  none");
    }
    for t in trial {
        println!("  {t}");
    }
    // The tripwire and File history, from transom-guard.
    match guard(&["status"]) {
        Ok(lines) => {
            for l in lines {
                let f: Vec<&str> = l.split('\t').collect();
                match f.as_slice() {
                    ["tripwire", on, files, secs] => println!("Ransomware tripwire: {on} ({files} existing files changed within {secs} s pauses a program)"),
                    ["event", id, t, user, _bottle, name, count, state, ex] => {
                        println!("  {} {name} ({user}): {count} files, such as {}: {state}{}", show_time(t.parse().unwrap_or(0)), ex.replace('|', ", "), if *state == "frozen" { format!(" (transom security answer {id} stop|continue|always)") } else { String::new() })
                    }
                    ["allowed", user, bottle] => println!("  always allowed: {bottle} ({user}; transom security allow-again {bottle} to watch it again)"),
                    ["backup", drive, present, last, bytes, versions, running, enc, every, err @ ..] => {
                        if drive.is_empty() {
                            println!("File history: no backup drive chosen (Settings, Security; or transom admin security backup-drive UUID plain|encrypt)");
                        } else {
                            println!("File history: backup drive {drive} ({present}, {enc}), every {} min; last backup {}{}{}", every.parse::<u64>().unwrap_or(0) / 60, if *last == "0" { "never".to_string() } else { format!("{} ({} MB copied, {versions} versions)", age(last.parse().unwrap_or(0)), bytes.parse::<u64>().unwrap_or(0) >> 20) }, if *running == "running" { "; one is running now" } else { "" }, err.first().filter(|e| !e.is_empty()).map(|e| format!("; last problem: {e}")).unwrap_or_default());
                        }
                    }
                    _ => println!("{l}"),
                }
            }
        }
        Err(e) => println!("Tripwire and File history: transom-guard isn't answering ({e})"),
    }
    Ok(())
}

/// One request to transom-guard; its answer's lines (until a lone `.`).
pub fn guard(args: &[&str]) -> Result<Vec<String>, String> {
    let mut s = std::os::unix::net::UnixStream::connect(transom_config::guard::SOCKET).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(30))).ok();
    s.write_all(format!("{}\n", args.join("\t")).as_bytes()).map_err(|e| e.to_string())?;
    let mut text = String::new();
    s.read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text.lines().take_while(|l| *l != ".").map(str::to_string).collect())
}

/// The backup drive's passphrase, typed twice (not echoed).
pub fn ask_passphrase() -> Result<String, String> {
    let read = |prompt: &str| -> Result<String, String> {
        eprint!("{prompt}");
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        let tty = unsafe { libc::tcgetattr(0, &mut t) } == 0;
        if tty {
            let mut quiet = t;
            quiet.c_lflag &= !libc::ECHO;
            unsafe { libc::tcsetattr(0, libc::TCSANOW, &quiet) };
        }
        let mut s = String::new();
        let r = std::io::stdin().read_line(&mut s);
        if tty {
            unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
            eprintln!();
        }
        r.map_err(|e| e.to_string())?;
        Ok(s.trim_end_matches(['\n', '\r']).to_string())
    };
    let a = read("A passphrase for the backup drive (to open it on another computer): ")?;
    if read("The same again: ")? != a {
        return Err("the two passphrases differ".into());
    }
    Ok(a)
}

fn full(path: &str) -> String {
    let p = transom_config::drives::from_windows(path, &transom_config::drives::list()).unwrap_or_else(|| PathBuf::from(path));
    let p = if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) };
    std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy().into_owned()
}

/// `transom security versions PATH`.
pub fn versions(path: &str) -> Result<(), String> {
    for l in guard(&["versions", &full(path)])? {
        let f: Vec<&str> = l.split('\t').collect();
        match f.as_slice() {
            ["version", stamp, t, size, _, kind] => println!("{stamp}  {}  {kind}{}", show_time(t.parse().unwrap_or(0)), if *kind == "file" { format!(", {size} bytes") } else { String::new() }),
            _ => return Err(l.strip_prefix("error ").unwrap_or(&l).to_string()),
        }
    }
    Ok(())
}

/// `transom security restore VERSION PATH [DEST]`.
pub fn restore(stamp: &str, path: &str, dest: Option<&str>) -> Result<(), String> {
    let p = full(path);
    let d = dest.map(full).unwrap_or_else(|| p.clone());
    guard_print(&["restore", stamp, &p, &d])
}

/// A request to transom-guard, its answer printed.
pub fn guard_print(args: &[&str]) -> Result<(), String> {
    for l in guard(args)? {
        if let Some(e) = l.strip_prefix("error ") {
            return Err(e.to_string());
        }
        println!("{}", l.strip_prefix("ok ").unwrap_or(&l));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_parse() {
        let mut d = Vec::new();
        super::domains("# header\nexample.com\n0.0.0.0 bad.example.org\n*.wild.example.net\nnot_a domain\nlocalhost\n", &mut d);
        assert_eq!(d, vec!["example.com", "bad.example.org", "wild.example.net"]);
        let mut h = Vec::new();
        super::url_hosts("# id,dateadded,url\n\"1\",\"2026-12-05\",\"http://evil.example.com/a.exe\",\"online\"\n", &mut h);
        assert_eq!(h, vec!["evil.example.com"]);
    }
}
