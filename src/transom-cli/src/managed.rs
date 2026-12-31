//! Managed mode (R13, docs/accounts.md, Managed mode): an organisation's
//! Transom settings, signed with its own key and published in the domain's
//! SYSVOL (`\\domain\SYSVOL\domain\transom\`: key.pub, settings.ini,
//! settings.ini.sig). A computer pins key.pub when it joins (authd runs
//! `fetch-key`); the `managed` service (`sync --loop`) fetches the settings
//! with the computer's own domain account, checks the signature, and keeps
//! them in /config/managed.ini, laid over system.ini and locked. It also
//! writes the computer's hardware report to the organisation's inventory
//! share once a day. `keygen` and `sign` are IT's tools, on any Transom.

use crate::Fail;
use std::path::{Path, PathBuf};
use std::process::Command;
use transom_config::updates;

const STATUS: &str = "/run/transom/managed-status";
const INVENTORY_SENT: &str = "/run/transom/managed-inventory-sent";

pub fn keygen(file: &str) -> Result<(), Fail> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let (seed, public) = updates::new_key()?;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file).and_then(|mut f| writeln!(f, "# A Transom settings key (managed mode): keep it secret.\n{seed}")).map_err(|e| format!("{file}: {e}"))?;
    let pub_file = format!("{file}.pub");
    std::fs::write(&pub_file, format!("# A Transom settings key's public half: put it in SYSVOL as transom\\key.pub.\n{public}\n")).map_err(|e| format!("{pub_file}: {e}"))?;
    println!("Made {file} (secret) and {pub_file}.\nThe key: {public}");
    Ok(())
}

pub fn sign(file: &str, key: &str) -> Result<(), Fail> {
    let seed = std::fs::read_to_string(key).map_err(|e| format!("{key}: {e}"))?;
    let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    // Checked before signing: a mistake would stop every computer taking it.
    let text = String::from_utf8(data.clone()).map_err(|_| format!("{file} isn't text"))?;
    transom_config::transom_ini::Document::parse(&text, file).map_err(|e| e.to_string())?;
    let sig = updates::sign(&seed, &data)?;
    let out = format!("{file}.sig");
    std::fs::write(&out, format!("{sig}\n")).map_err(|e| format!("{out}: {e}"))?;
    println!("Signed: {out}. Put {file} and {out} in SYSVOL as transom\\settings.ini and transom\\settings.ini.sig.");
    Ok(())
}

/// `transom scripts sign FILE --key KEY` (R13): FILE.sig, the signature of
/// the script as it is (any change needs a new signature).
pub fn sign_script(file: &str, key: &str) -> Result<(), Fail> {
    let seed = std::fs::read_to_string(key).map_err(|e| format!("{key}: {e}"))?;
    let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let sig = updates::sign(&seed, &data)?;
    let out = format!("{file}.sig");
    std::fs::write(&out, format!("{sig}\n")).map_err(|e| format!("{out}: {e}"))?;
    println!("Signed: {out} (keep it beside the script).");
    Ok(())
}

/// Gets a file from the domain's SYSVOL (`transom\NAME`) with the computer's
/// own account, into `to`.
fn sysvol_get(name: &str, to: &Path) -> Result<(), String> {
    let d = transom_config::domain();
    let Some(domain) = d.name.clone().filter(|_| d.joined()) else { return Err("this computer isn't in a domain".into()) };
    let _ = std::fs::remove_file(to);
    let out = Command::new("/usr/bin/smbclient")
        .args([&format!("//{domain}/SYSVOL"), "--machine-pass", "-s", "/run/transom/generated/smb.conf", "-c"])
        .arg(format!("get \"{domain}\\transom\\{name}\" \"{}\"", to.display()))
        .output()
        .map_err(|e| format!("smbclient: {e}"))?;
    if to.exists() {
        Ok(())
    } else {
        let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        Err(if text.contains("NT_STATUS_OBJECT_NAME_NOT_FOUND") || text.contains("NT_STATUS_OBJECT_PATH_NOT_FOUND") {
            format!("there is no transom\\{name} in the domain's SYSVOL")
        } else {
            format!("SYSVOL: {}", text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("smbclient failed").trim())
        })
    }
}

fn work_dir() -> Result<PathBuf, String> {
    let d = PathBuf::from("/run/transom/managed");
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let _ = std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    Ok(d)
}

/// `transom managed fetch-key` (authd, as root, at joining): pins key.pub.
pub fn fetch_key() -> Result<(), Fail> {
    root()?;
    let tmp = work_dir()?.join("key.pub");
    sysvol_get("key.pub", &tmp)?;
    let key = std::fs::read_to_string(&tmp).ok().and_then(|t| updates::public_key(&t)).ok_or_else(|| "transom\\key.pub in SYSVOL isn't a Transom settings key".to_string())?;
    std::fs::create_dir_all(transom_config::MANAGED_KEYS).map_err(|e| e.to_string())?;
    std::fs::write(Path::new(transom_config::MANAGED_KEYS).join("organisation.pub"), format!("# Pinned from the domain's SYSVOL when this computer joined.\n{key}\n")).map_err(|e| e.to_string())?;
    println!("{key}");
    Ok(())
}

fn root() -> Result<(), Fail> {
    if unsafe { libc::geteuid() } != 0 {
        return Err(Fail::Error("this runs as root (transom admin managed sync asks for an administrator)".into()));
    }
    Ok(())
}

fn set_status(text: &str) {
    let now = std::process::Command::new("date").arg("+%Y-%m-%d %H:%M").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let _ = std::fs::write(STATUS, format!("{now} {text}\n"));
    println!("managed: {text}");
}

/// One fetch of the organisation's settings: verified, then applied if they
/// changed; a bad signature or bad settings keep the last good ones.
fn sync_once() -> Result<String, String> {
    if !Path::new(transom_config::MANAGED_KEYS).is_dir() {
        return Err("no settings key is pinned (transom admin managed pin)".into());
    }
    let dir = work_dir()?;
    let (ini, sig) = (dir.join("settings.ini"), dir.join("settings.ini.sig"));
    sysvol_get("settings.ini", &ini)?;
    sysvol_get("settings.ini.sig", &sig)?;
    let data = std::fs::read(&ini).map_err(|e| e.to_string())?;
    let signature = std::fs::read_to_string(&sig).map_err(|e| e.to_string())?;
    updates::verify(&data, signature.trim(), Path::new(transom_config::MANAGED_KEYS)).map_err(|_| "the settings in SYSVOL aren't signed by the organisation's pinned key: the last good ones stay".to_string())?;
    let text = String::from_utf8(data).map_err(|_| "the settings aren't text".to_string())?;
    let doc = transom_config::transom_ini::Document::parse(&text, transom_config::MANAGED).map_err(|e| format!("the settings have a mistake ({e}): the last good ones stay"))?;
    // Checked as they will be read: laid over the computer's own.
    let mut whole = transom_config::transom_ini::Document::load(Path::new(transom_config::DEFAULTS)).map_err(|e| e.to_string())?;
    if let Ok(o) = transom_config::transom_ini::Document::load(Path::new(transom_config::OVERRIDES)) {
        whole.layer(o);
    }
    whole.layer(doc);
    transom_config::Config::from_doc(whole).map_err(|e| format!("the settings have a mistake ({e}): the last good ones stay"))?;
    if std::fs::read_to_string(transom_config::MANAGED).is_ok_and(|old| old == text) {
        return Ok("the organisation's settings are up to date".into());
    }
    let tmp = format!("{}.new", transom_config::MANAGED);
    std::fs::write(&tmp, &text).and_then(|_| std::fs::rename(&tmp, transom_config::MANAGED)).map_err(|e| e.to_string())?;
    let _ = Command::new("/usr/bin/transom").arg("generate").status();
    // Drive rules for limited accounts take effect at once.
    if let Ok(mut s) = std::os::unix::net::UnixStream::connect("/run/transom/volumes.sock") {
        use std::io::Write;
        let _ = s.write_all(b"reload -\n");
    }
    Ok("the organisation's settings changed and apply now (most at the next start)".into())
}

/// The computer's hardware report to the organisation's inventory share,
/// once a day.
fn inventory() {
    let Some(share) = transom_config::managed().inventory else { return };
    let due = std::fs::metadata(INVENTORY_SENT).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|e| e.as_secs() >= 86_400);
    if !due {
        return;
    }
    let Some((server, sh, folder)) = transom_config::drives::parse_unc(&share) else { return };
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
    let Ok(dir) = work_dir() else { return };
    let report = dir.join(format!("{host}.txt"));
    let _ = Command::new("/usr/lib/transom/hardware-report").arg(&report).output();
    if !report.exists() {
        return set_status("inventory: the hardware report couldn't be made");
    }
    let mut cmds = String::new();
    if !folder.is_empty() {
        cmds.push_str(&format!("cd \"{folder}\"; "));
    }
    cmds.push_str(&format!("put \"{}\" \"{host}.txt\"", report.display()));
    let out = Command::new("/usr/bin/smbclient").args([&format!("//{server}/{sh}"), "--machine-pass", "-s", "/run/transom/generated/smb.conf", "-c", &cmds]).output();
    match out {
        Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("NT_STATUS") => {
            let _ = std::fs::write(INVENTORY_SENT, "");
            println!("managed: inventory sent to {share}");
        }
        Ok(o) => println!("managed: inventory to {share}: {}", String::from_utf8_lossy(&o.stdout).lines().chain(String::from_utf8_lossy(&o.stderr).lines()).filter(|l| !l.trim().is_empty()).last().unwrap_or("failed")),
        Err(e) => println!("managed: inventory: smbclient: {e}"),
    }
}

/// `transom managed sync [--loop]` (root: the managed service, or authd).
pub fn sync(forever: bool) -> Result<(), Fail> {
    root()?;
    loop {
        match sync_once() {
            Ok(t) => set_status(&t),
            Err(e) => set_status(&format!("not updated: {e}")),
        }
        inventory();
        if !forever {
            let s = std::fs::read_to_string(STATUS).unwrap_or_default();
            println!("{}", s.trim());
            return if s.contains("not updated") { Err(Fail::Error(s.trim().to_string())) } else { Ok(()) };
        }
        std::thread::sleep(transom_config::managed().refresh);
    }
}

/// `transom managed`: the pinned key, the last fetch, what is locked.
pub fn status() -> Result<(), Fail> {
    let key = std::fs::read_to_string(Path::new(transom_config::MANAGED_KEYS).join("organisation.pub")).ok().and_then(|t| updates::public_key(&t));
    match key {
        None => println!("Not managed (no organisation settings key is pinned)."),
        Some(k) => {
            println!("Managed by the domain: settings key {k}");
            println!("Last fetch:  {}", std::fs::read_to_string(STATUS).unwrap_or_else(|_| "not yet".into()).trim());
            let locked = transom_config::managed_settings();
            println!("Locked:      {}", if locked.is_empty() { "nothing yet".to_string() } else { locked.iter().map(|(s, k)| format!("[{s}] {k}")).collect::<Vec<_>>().join(", ") });
        }
    }
    Ok(())
}
