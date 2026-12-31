//! Install Transom (roadmap step 13; docs/updates.md): the live disc's
//! installer. It gathers the disk, what the computer is for, its name and
//! the first account, then asks transom-authd to install (one approval on
//! the secure prompt). The password goes to authd over its socket, never on
//! a command line.

use crate::{DiskRow, InstallerWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use transom_config::proto;

struct Disk {
    name: String,
    size: u64,
    label: String,
    /// Free space Transom could go in, beside what is there (bytes; 0: no).
    free: u64,
    /// Whether it has partitions now.
    used: bool,
}

/// A device's udev properties (readable by everyone).
fn udev(dev_numbers: &str) -> String {
    std::fs::read_to_string(format!("/run/udev/data/b{dev_numbers}")).unwrap_or_default()
}

/// The free space beside a disk's partitions (512-byte sectors in sysfs),
/// when it is a GPT disk with an EFI system partition; 0 otherwise.
fn free_beside(path: &std::path::Path, sectors: u64) -> (u64, bool) {
    let mut parts: Vec<(u64, u64)> = Vec::new();
    let mut esp = false;
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        let p = e.path();
        if !p.join("partition").exists() {
            continue;
        }
        let read = |f: &str| std::fs::read_to_string(p.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        parts.push((read("start").parse().unwrap_or(0), read("size").parse().unwrap_or(0)));
        let props = udev(&read("dev"));
        esp |= props.lines().any(|l| l.eq_ignore_ascii_case("E:ID_PART_ENTRY_TYPE=c12a7328-f81f-11d2-ba4b-00a0c93ec93b"));
        if ["TRANSOM-SYSTEM", "TRANSOM-DATA"].iter().any(|n| props.lines().any(|l| l == format!("E:ID_PART_ENTRY_NAME={n}"))) {
            return (0, true);
        }
    }
    let used = !parts.is_empty();
    let gpt = udev(&std::fs::read_to_string(path.join("dev")).unwrap_or_default().trim().to_string()).lines().any(|l| l == "E:ID_PART_TABLE_TYPE=gpt");
    if !used || !gpt || !esp {
        return (0, used);
    }
    parts.sort();
    let (mut cursor, mut best) = (2048u64, 0u64);
    for (s, len) in parts.iter().copied().chain(std::iter::once((sectors.saturating_sub(34), 0))) {
        if s > cursor {
            best = best.max((s - cursor) / 2048 * 2048);
        }
        cursor = cursor.max((s + len).div_ceil(2048) * 2048);
    }
    (best * 512, used)
}

/// Whole disks of 16 GB or more, not the one Transom is running from.
fn disks() -> Vec<Disk> {
    let medium = medium_disk();
    let Ok(rd) = std::fs::read_dir("/sys/block") else { return Vec::new() };
    let mut v: Vec<Disk> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if ["loop", "ram", "zram", "sr", "dm-", "md", "fd"].iter().any(|p| name.starts_with(p)) || Some(&name) == medium.as_ref() {
                return None;
            }
            let read = |f: &str| std::fs::read_to_string(e.path().join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
            let size = read("size").parse::<u64>().unwrap_or(0) * 512;
            if size < 16_000_000_000 {
                return None;
            }
            let model = read("device/model");
            let removable = read("removable") == "1";
            let kind = if name.starts_with("nvme") { "NVMe drive" } else if removable { "removable drive" } else { "disk" };
            let label = format!("{} GB {kind}{}", size / 1_000_000_000, if model.is_empty() { String::new() } else { format!(", {model}") });
            let (free, used) = free_beside(&e.path(), size / 512);
            Some(Disk { name, size, label, free: if free >= 16_000_000_000 { free } else { 0 }, used })
        })
        .collect();
    v.sort_by_key(|d| d.name.clone());
    v
}

fn medium_disk() -> Option<String> {
    let info = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let dev = info.lines().find(|l| l.split(' ').nth(4) == Some("/run/medium"))?.split(" - ").nth(1)?.split(' ').nth(1)?.trim_start_matches("/dev/").to_string();
    let real = std::fs::canonicalize(format!("/sys/class/block/{dev}")).ok()?;
    if real.join("partition").exists() { real.parent()?.file_name().map(|n| n.to_string_lossy().into_owned()) } else { Some(dev) }
}

/// An account name from a full name: the first word, lower case.
fn suggest(full: &str) -> String {
    full.split_whitespace().next().unwrap_or("").to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect::<String>().trim_start_matches(|c: char| !c.is_ascii_lowercase()).to_string()
}

/// Asks authd to install; it asks on the secure prompt, then this waits.
pub(crate) fn request(fields: &[&str]) -> Result<String, String> {
    let conn = UnixStream::connect(proto::SOCKET).map_err(|e| format!("the authorisation service: {e}"))?;
    let mut msg = vec!["request"];
    msg.extend_from_slice(fields);
    proto::send(&conn, &msg).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(conn.try_clone().map_err(|e| e.to_string())?);
    let first = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    match (first[0].as_str(), first.get(1).map(String::as_str)) {
        ("error", _) => Err(first.get(1).cloned().unwrap_or_default()),
        ("prompt", Some(kind @ ("secure" | "none"))) => {
            // Nothing to ask (saving a Wi-Fi network at the computer): the
            // service still waits for a go-ahead.
            if kind == "none" {
                proto::send(&conn, &["approve"]).map_err(|e| e.to_string())?;
            }
            let ans = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
            if ans[0] == "ok" { Ok(ans.get(1).cloned().unwrap_or_default()) } else { Err(ans.get(1).cloned().unwrap_or_default()) }
        }
        _ => Err("start the installer from the desktop (the approval is asked on the secure prompt)".into()),
    }
}

const KINDS: [&str; 3] = ["desktop", "server", "both"];

/// Common keyboard layouts (XKB name, what it is), first the default.
const LAYOUTS: &[(&str, &str)] = &[
    ("us", "English (US)"), ("gb", "English (UK)"), ("de", "German"), ("fr", "French"), ("es", "Spanish"), ("latam", "Spanish (Latin America)"),
    ("it", "Italian"), ("pt", "Portuguese"), ("br", "Portuguese (Brazil)"), ("nl", "Dutch"), ("be", "Belgian"), ("ch", "Swiss German"),
    ("ca", "Canadian French"), ("se", "Swedish"), ("no", "Norwegian"), ("dk", "Danish"), ("fi", "Finnish"), ("is", "Icelandic"),
    ("ie", "Irish"), ("pl", "Polish"), ("cz", "Czech"), ("sk", "Slovak"), ("hu", "Hungarian"), ("ro", "Romanian"), ("gr", "Greek"),
    ("tr", "Turkish"), ("ru", "Russian"), ("ua", "Ukrainian"), ("il", "Hebrew"), ("ara", "Arabic"), ("in", "Indian"), ("jp", "Japanese"),
    ("kr", "Korean"),
];

/// Every time zone (zone1970.tab), sorted, with UTC first.
fn zones() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab")
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split('\t').nth(2).map(String::from))
        .collect();
    v.sort();
    v.dedup();
    v.insert(0, "UTC".into());
    v
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    let w = InstallerWindow::new().map_err(|e| e.to_string())?;
    if transom_config::updates::running_slot().is_some() {
        w.set_message("This Transom is already installed. To install it on another disk, start the computer from the live disc or USB stick.".into());
    }
    let zone_names = zones();
    w.set_zones(ModelRc::new(VecModel::from(zone_names.iter().map(|z| slint::SharedString::from(z.as_str())).collect::<Vec<_>>())));
    w.set_layouts(ModelRc::new(VecModel::from(LAYOUTS.iter().map(|(k, n)| slint::SharedString::from(format!("{n} ({k})"))).collect::<Vec<_>>())));
    let found = disks();
    w.set_disks(ModelRc::new(VecModel::from(
        found
            .iter()
            .map(|d| DiskRow {
                name: d.label.clone().into(),
                detail: format!("/dev/{}{}", d.name, if d.free > 0 { format!(" · has partitions, {} GB free beside them", d.free / 1_000_000_000) } else if d.used { " · has partitions".into() } else { String::new() }).into(),
                free: if d.free > 0 { format!("{} GB", d.free / 1_000_000_000).into() } else { "".into() },
            })
            .collect::<Vec<_>>(),
    )));
    if found.len() == 1 {
        w.set_disk(0);
    }
    let names: Vec<(String, u64, u64)> = found.iter().map(|d| (d.name.clone(), d.size, d.free)).collect();
    let weak = w.as_weak();
    w.on_full_name_edited(move |full| {
        let Some(w) = weak.upgrade() else { return };
        // Suggest the account name until it is changed by hand.
        let suggested = suggest(&full);
        if w.get_account().is_empty() || suggest(&full[..full.len().saturating_sub(1)]) == w.get_account().as_str() || suggested.starts_with(w.get_account().as_str()) {
            w.set_account(suggested.into());
        }
    });
    let weak = w.as_weak();
    w.on_back(move || {
        if let Some(w) = weak.upgrade() {
            w.set_problem("".into());
            w.set_step((w.get_step() - 1).max(0));
        }
    });
    let weak = w.as_weak();
    w.on_next(move || {
        let Some(w) = weak.upgrade() else { return };
        w.set_problem("".into());
        let step = w.get_step();
        let problem = match step {
            1 if w.get_disk() < 0 => Some("Choose a disk.".to_string()),
            4 => {
                let host = w.get_hostname().to_string();
                let account = w.get_account().to_string();
                if host.is_empty() || host.len() > 63 || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    Some("The computer name can have letters, digits and '-'.".into())
                } else if !transom_config::accounts::valid_name(&account) {
                    Some("The account name must start with a lower-case letter, then letters, digits, '-' or '_'.".into())
                } else if let Err(e) = transom_config::password::check_new(&w.get_password()) {
                    Some(format!("The password: {e}."))
                } else if w.get_password() != w.get_password2() {
                    Some("The two passwords are different.".into())
                } else if w.get_encrypt() && w.get_passphrase().chars().count() < 8 {
                    Some("The encryption passphrase needs at least 8 characters.".into())
                } else if w.get_encrypt() && w.get_passphrase() != w.get_passphrase2() {
                    Some("The two passphrases are different.".into())
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(p) = problem {
            w.set_problem(p.into());
            return;
        }
        let disk = names.get(w.get_disk().max(0) as usize).cloned();
        // Beside what is there only on a disk with room for it.
        let beside = w.get_beside() && disk.as_ref().is_some_and(|d| d.2 > 0);
        let zone = zone_names.get(w.get_zone().max(0) as usize).cloned().unwrap_or_else(|| "UTC".into());
        let layout = LAYOUTS.get(w.get_layout().max(0) as usize).map(|l| l.0).unwrap_or("us");
        if step == 4 {
            let (d, size, free) = disk.clone().unwrap_or_default();
            let where_ = if beside { format!("Disk: /dev/{d}: Transom goes in its {} GB of free space; the partitions on it are kept.", free / 1_000_000_000) } else { format!("Disk: /dev/{d}, {} GB. EVERYTHING ON IT IS ERASED.", size / 1_000_000_000) };
            w.set_summary(
                format!(
                    "{where_}\nThe computer: {}, for {}; time zone {zone}, keyboard {layout}{}.\nYour account: {} ({}), an administrator.\n{}\n\nInstall asks for your approval on the secure prompt.",
                    w.get_hostname(),
                    ["using at the desktop", "serving other computers (no desktop)", "the desktop and server roles"][w.get_kind() as usize],
                    if w.get_nonfree() { "" } else { "; without manufacturer drivers" },
                    w.get_account(),
                    if w.get_full_name().is_empty() { "no full name".into() } else { w.get_full_name().to_string() },
                    if w.get_encrypt() { "Your files and settings are encrypted: Transom asks for the passphrase at every start. Without it they can't be read, by anyone." } else { "Not encrypted." }
                )
                .into(),
            );
        }
        if step == 5 {
            let Some((d, _, _)) = disk else { return };
            w.set_step(6);
            let fields: Vec<String> = vec![
                "install-disk".into(),
                d,
                w.get_hostname().to_string(),
                KINDS[w.get_kind() as usize].into(),
                w.get_account().to_string(),
                w.get_full_name().to_string(),
                w.get_password().to_string(),
                if w.get_encrypt() { w.get_passphrase().to_string() } else { String::new() },
                zone,
                layout.to_string(),
                if w.get_nonfree() { "yes".into() } else { "no".into() },
                if beside { "beside".into() } else { "erase".into() },
            ];
            let weak = w.as_weak();
            std::thread::spawn(move || {
                let f: Vec<&str> = fields.iter().map(String::as_str).collect();
                let result = request(&f);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak.upgrade() else { return };
                    w.set_password("".into());
                    w.set_password2("".into());
                    w.set_passphrase("".into());
                    w.set_passphrase2("".into());
                    match result {
                        Ok(text) => {
                            // The recovery key (R15) on a line of its own.
                            let key = text.lines().find_map(|l| l.strip_prefix("Recovery key: ")).unwrap_or("").trim().to_string();
                            w.set_rec_key(key.into());
                            // authd's reply ends with the terminal's way to restart; here the
                            // Restart button does that.
                            let text = text.split(". Remove the disc").next().unwrap_or(text.as_str()).trim_end_matches('.');
                            w.set_summary(format!("{text}.\n\nRemove the disc or USB stick, then press Restart. You'll sign in as {}.", w.get_account()).into());
                            w.set_step(7);
                        }
                        Err(e) => {
                            w.set_step(5);
                            w.set_message(if e.contains("cancelled") || e.contains("refused") { "Not installed: the approval was refused.".into() } else { format!("Not installed: {e}").into() });
                        }
                    }
                });
            });
            return;
        }
        w.set_step(step + 1);
    });
    let weak = w.as_weak();
    w.on_save_key(move || {
        let Some(w) = weak.upgrade() else { return };
        let key = w.get_rec_key().to_string();
        let host = w.get_hostname().to_string();
        let opts = crate::filedialog::Options { saving: true, start: None, file_name: format!("Transom recovery key for {host}.txt"), filters: Vec::new(), folder: false };
        let back = w.as_weak();
        let _ = crate::filedialog::show(opts, move |chosen: Option<std::path::PathBuf>| {
            let Some(p) = chosen else { return };
            let text = format!("Transom recovery key for {host}\r\n\r\n{key}\r\n\r\nAt the sign-in screen, Forgot password takes this key, an account's name and a new\r\npassword. Keep it apart from the computer.\r\n");
            let msg = match std::fs::write(&p, text) {
                Ok(()) => format!("Saved to {}.", p.display()),
                Err(e) => format!("Not saved: {e}"),
            };
            if let Some(w) = back.upgrade() {
                w.set_message(msg.into());
            }
        });
    });
    // Reset a password (R15): on the Transom installed on a disk here.
    let weak = w.as_weak();
    w.on_reset(move || {
        let Some(w) = weak.upgrade() else { return };
        if let Err(e) = transom_config::password::check_new(&w.get_password()) {
            w.set_summary(format!("The password: {e}.").into());
            return;
        }
        let fields: Vec<String> = vec!["reset-password".into(), w.get_account().to_string(), w.get_password().to_string(), w.get_passphrase().to_string()];
        w.set_summary("Looking for Transom on this computer's disks …".into());
        let weak = w.as_weak();
        std::thread::spawn(move || {
            let f: Vec<&str> = fields.iter().map(String::as_str).collect();
            let result = request(&f);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(w) = weak.upgrade() else { return };
                w.set_password("".into());
                w.set_password2("".into());
                w.set_passphrase("".into());
                w.set_summary(match result {
                    Ok(t) => t.into(),
                    Err(e) => format!("Not changed: {e}").into(),
                });
            });
        });
    });
    w.on_restart(|| {
        let _ = std::process::Command::new("transom").arg("reboot").stdin(std::process::Stdio::null()).spawn();
    });
    let weak = w.as_weak();
    w.on_dismiss(move || {
        if let Some(w) = weak.upgrade() {
            w.set_message("".into());
        }
    });
    w.run().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names() {
        assert_eq!(suggest("Robin Brown"), "robin");
        assert_eq!(suggest("  Ann-Marie Smith"), "ann-marie");
        assert_eq!(suggest("Éric"), "ric");
        assert_eq!(suggest(""), "");
    }
}
