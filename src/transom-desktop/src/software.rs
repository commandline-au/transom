//! Software (design 5.6): getting, updating and removing programs in one
//! window. Flatpak apps come from the repositories Transom knows (Flathub);
//! installing or removing one for everyone, or refreshing the list, goes
//! through transom-authd, which asks on the secure prompt. Windows programs
//! are the bottles in C:\Programs: installed from their setup file (as
//! double-clicking it in File Explorer does) and removed here.
//!
//! The work runs in threads (Flatpak can take a while); the window shows
//! which row is busy and says what went wrong, if anything did.

use crate::{SoftwareWindow, SwApp};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// A Flatpak app: its id, the repository it comes from, and whether it
    /// is (or would be) installed for everyone.
    Flatpak { id: String, remote: String, system: bool },
    /// A Windows program in its bottle.
    Bottle { id: String },
}

#[derive(Clone, Debug)]
struct Item {
    kind: Kind,
    name: String,
    detail: String,
    scope: String,
    action: &'static str,
    /// An installed Flatpak app: whether it may open the drives (D:, E: ...).
    drives: Option<bool>,
}

struct Sw {
    w: slint::Weak<SoftwareWindow>,
    items: Vec<Item>,
    busy: Option<usize>,
    tab: i32,
}

thread_local! {
    static S: RefCell<Option<Sw>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&mut Sw)) {
    S.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(t) = s.as_mut() {
                f(t);
            }
        }
    });
}

/// Runs a command; its output, or what went wrong in one line. It runs in
/// a session of its own, with no terminal, so `transom` asks for approval on
/// the secure prompt even when Software was started from a terminal.
fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let out = c.output().map_err(|e| format!("{cmd}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout);
    }
    let err: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| !l.starts_with("Authorisation needed") && !l.starts_with("Approve or refuse") && !l.trim().is_empty())
        .map(|l| l.trim_start_matches("transom: ").trim_start_matches("error: ").to_string())
        .collect();
    Err(if err.is_empty() { format!("{cmd} failed") } else { err.join(" ") })
}

/// The same, for the other apps (Settings).
pub(crate) fn run_quiet(cmd: &str, args: &[&str]) -> Result<String, String> {
    run(cmd, args)
}

/// Tab-separated columns of a Flatpak listing.
fn rows(text: &str) -> Vec<Vec<String>> {
    text.lines().filter(|l| l.contains('\t')).map(|l| l.split('\t').map(|c| c.trim().to_string()).collect()).collect()
}

/// Whether a Flatpak app may open Transom's drives (/volumes: D:, E: ...),
/// by this person's own setting for it (a Flatpak app sees only the home
/// folder unless it asks; Steam's library on D:, the maintainer, 2026-11-24).
fn drives_allowed(id: &str) -> bool {
    let shown = run_quiet("flatpak", &["override", "--user", "--show", id]).unwrap_or_default();
    shown.lines().filter_map(|l| l.strip_prefix("filesystems=")).any(|v| v.split(';').any(|f| f == "/volumes" || f.starts_with("/volumes/")))
}

fn installed() -> Vec<Item> {
    let mut v = Vec::new();
    for r in rows(&run("flatpak", &["list", "--app", "--columns=application,name,version,origin,installation"]).unwrap_or_default()) {
        let [id, name, version, origin, inst, ..] = r.as_slice() else { continue };
        let system = inst != "user";
        v.push(Item {
            kind: Kind::Flatpak { id: id.clone(), remote: origin.clone(), system },
            name: if name.is_empty() { id.clone() } else { name.clone() },
            detail: format!("Flatpak app{} · {id}", if version.is_empty() { String::new() } else { format!(" {version}") }),
            scope: if system { "For everyone".into() } else { "Just you".into() },
            action: "Remove",
            drives: Some(drives_allowed(id)),
        });
    }
    for b in transom_config::bottle::list().into_iter().flatten() {
        v.push(Item { kind: Kind::Bottle { id: b.id.clone() }, name: b.name.clone(), detail: format!("Windows program · C:\\Programs\\{}", b.id), scope: "For everyone".into(), action: "Remove", drives: None });
    }
    v.sort_by_key(|i| i.name.to_lowercase());
    v
}

/// One app in a repository's list (AppStream).
#[derive(Clone, Debug, PartialEq)]
struct Listed {
    remote: String,
    id: String,
    name: String,
    summary: String,
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The text of the first `<tag>` (without attributes, so the untranslated
/// one) in a component.
fn tag(block: &str, t: &str) -> Option<String> {
    let open = format!("<{t}>");
    let a = block.find(&open)? + open.len();
    let b = block[a..].find(&format!("</{t}>"))? + a;
    Some(unescape(block[a..b].trim()))
}

/// The apps in one AppStream list (appstream.xml): runtimes left out.
fn parse_list(remote: &str, xml: &str) -> Vec<Listed> {
    let mut v = Vec::new();
    for block in xml.split("<component").skip(1) {
        let block = block.split("</component>").next().unwrap_or("");
        let Some(id) = tag(block, "id") else { continue };
        if block.contains("<bundle type=\"flatpak\"") && !block.contains(">app/") {
            continue;
        }
        let id = id.trim_end_matches(".desktop").to_string();
        let name = tag(block, "name").unwrap_or_else(|| id.clone());
        v.push(Listed { remote: remote.to_string(), id, name, summary: tag(block, "summary").unwrap_or_default() });
    }
    v
}

/// Every repository's list of apps, for everyone's and this person's
/// installation. A repository whose list hasn't been fetched (offline, say)
/// is just left out.
fn catalogue() -> Vec<Listed> {
    let mut dirs = vec![std::path::PathBuf::from("/var/lib/flatpak/appstream")];
    if let Ok(h) = std::env::var("HOME") {
        dirs.push(std::path::Path::new(&h).join(".local/share/flatpak/appstream"));
    }
    let mut v = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let remote = e.file_name().to_string_lossy().into_owned();
            if let Ok(xml) = std::fs::read_to_string(e.path().join("x86_64/active/appstream.xml")) {
                for l in parse_list(&remote, &xml) {
                    if !v.iter().any(|o: &Listed| o.id == l.id) {
                        v.push(l);
                    }
                }
            }
        }
    }
    v
}

/// Apps whose name, id or description has every word searched for; names
/// that match come first.
fn matching(list: &[Listed], query: &str) -> Vec<Listed> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    let mut hits: Vec<(u8, Listed)> = list
        .iter()
        .filter(|l| {
            let hay = format!("{} {} {}", l.name, l.id, l.summary).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|l| (if words.iter().all(|w| l.name.to_lowercase().contains(w.as_str())) { 0 } else { 1 }, l.clone()))
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
    hits.into_iter().map(|h| h.1).take(100).collect()
}

fn search(query: &str) -> (Vec<Item>, String) {
    let list = catalogue();
    if list.is_empty() {
        return (Vec::new(), "There's no list of apps yet: Refresh the list (it needs the internet).".into());
    }
    let have: Vec<String> = rows(&run("flatpak", &["list", "--app", "--columns=application"]).unwrap_or_default()).into_iter().filter_map(|r| r.into_iter().next()).collect();
    let v: Vec<Item> = matching(&list, query)
        .into_iter()
        .map(|l| {
            let installed = have.iter().any(|h| *h == l.id);
            Item {
                kind: Kind::Flatpak { id: l.id.clone(), remote: l.remote.clone(), system: true },
                name: l.name,
                detail: format!("{} · {}", l.summary, l.id),
                scope: if installed { "Installed".into() } else { l.remote },
                action: if installed { "" } else { "Install" },
                drives: None,
            }
        })
        .collect();
    let n = v.len();
    (v, if n == 0 { format!("Nothing found for \"{query}\".") } else { format!("{n} found") })
}

fn updates() -> Vec<Item> {
    let mut v = Vec::new();
    for (system, flag) in [(true, "--system"), (false, "--user")] {
        for r in rows(&run("flatpak", &["remote-ls", "--updates", "--app", flag, "--columns=application,name,version,origin"]).unwrap_or_default()) {
            let [id, name, version, origin, ..] = r.as_slice() else { continue };
            v.push(Item {
                kind: Kind::Flatpak { id: id.clone(), remote: origin.clone(), system },
                name: if name.is_empty() { id.clone() } else { name.clone() },
                detail: format!("Flatpak app · {id}{}", if version.is_empty() { String::new() } else { format!(" · new: {version}") }),
                scope: if system { "For everyone".into() } else { "Just you".into() },
                action: "Update",
                drives: None,
            });
        }
    }
    v
}

/// What Update all runs: one's own apps first, which needs no approval; then
/// everyone's, which does, so only when there is something for it to do.
fn update_all(items: &[Item]) -> Vec<(&'static str, Vec<String>)> {
    let any = |mine: bool| items.iter().any(|i| matches!(i.kind, Kind::Flatpak { system, .. } if system != mine));
    let mut v = Vec::new();
    if any(true) {
        v.push(("flatpak", ["--user", "update", "-y", "--noninteractive"].map(String::from).to_vec()));
    }
    if any(false) {
        v.push(("transom", ["admin", "flatpak", "update"].map(String::from).to_vec()));
    }
    v
}

impl Sw {
    fn show(&self, summary: &str) {
        let Some(w) = self.w.upgrade() else { return };
        let rows: Vec<SwApp> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| SwApp { name: it.name.clone().into(), detail: it.detail.clone().into(), scope: it.scope.clone().into(), action: it.action.into(), busy: self.busy == Some(i), drives: it.drives.map_or(-1, i32::from) })
            .collect();
        w.set_apps(ModelRc::new(VecModel::from(rows)));
        w.set_summary(summary.into());
    }

    /// Fills a page in a thread; the results replace the list when they come.
    fn load(&mut self, tab: i32, query: String) {
        self.tab = tab;
        self.items.clear();
        self.busy = None;
        self.show(match tab {
            0 if query.is_empty() => "Type the name of an app, or what it does, and press Enter.",
            0 => "Searching…",
            1 => "Looking…",
            _ => "Checking for updates…",
        });
        if tab == 0 && query.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            let (items, summary) = match tab {
                0 => search(&query),
                1 => {
                    let v = installed();
                    let n = v.len();
                    (v, format!("{n} installed (Flatpak apps and Windows programs)"))
                }
                _ => {
                    let v = updates();
                    let s = if v.is_empty() { "Everything is up to date.".to_string() } else { format!("{} to update", v.len()) };
                    (v, s)
                }
            };
            let _ = slint::invoke_from_event_loop(move || {
                with(|t| {
                    if t.tab == tab {
                        t.items = items;
                        t.show(&summary);
                    }
                })
            });
        });
    }

    /// The row's button.
    fn act(&mut self, i: usize) {
        if self.busy.is_some() {
            return;
        }
        let Some(item) = self.items.get(i).cloned() else { return };
        // Removing one's own app asks nothing of the administrator, so it is
        // asked here: the button wants a second press.
        if let (Kind::Flatpak { system: false, .. }, "Remove") = (&item.kind, item.action) {
            self.items[i].action = "Really remove";
            self.show(&format!("Press again to remove {}. The files it made are kept.", item.name));
            return;
        }
        let (cmd, args): (&str, Vec<String>) = match (&item.kind, item.action) {
            (Kind::Flatpak { id, remote, .. }, "Install") => ("transom", vec!["admin".into(), "flatpak".into(), "install".into(), remote.clone(), id.clone()]),
            (Kind::Flatpak { id, system: true, .. }, "Remove") => ("transom", vec!["admin".into(), "flatpak".into(), "remove".into(), id.clone()]),
            (Kind::Flatpak { id, system: false, .. }, "Really remove") => ("flatpak", vec!["--user".into(), "uninstall".into(), "-y".into(), "--noninteractive".into(), id.clone()]),
            (Kind::Flatpak { id, system: true, .. }, "Update") => ("transom", vec!["admin".into(), "flatpak".into(), "update".into(), id.clone()]),
            (Kind::Flatpak { id, system: false, .. }, "Update") => ("flatpak", vec!["--user".into(), "update".into(), "-y".into(), "--noninteractive".into(), id.clone()]),
            // As the start menu's Uninstall: this account's settings for the
            // program go too.
            (Kind::Bottle { id }, "Remove") => ("transom-bottle", vec!["remove".into(), id.clone()]),
            _ => return,
        };
        self.busy = Some(i);
        self.show(&format!("{} {}…", match item.action { "Install" => "Installing", "Update" => "Updating", _ => "Removing" }, item.name));
        self.background(vec![(cmd, args)]);
    }

    /// The row's Drives box: the app may open the drives (D:, E: ...), or not,
    /// from its next start. The person's own setting: no approval asked.
    fn drives(&mut self, i: usize, on: bool) {
        if self.busy.is_some() {
            return;
        }
        let Some(Item { kind: Kind::Flatpak { id, .. }, name, .. }) = self.items.get(i).cloned() else { return };
        self.busy = Some(i);
        self.show(&format!("{name} {} your drives from its next start…", if on { "can open" } else { "can't open" }));
        let flag = if on { "--filesystem=/volumes" } else { "--nofilesystem=/volumes" };
        self.background(vec![("flatpak", vec!["override".into(), "--user".into(), flag.into(), id])]);
    }

    /// Runs changes in a thread, one after the other until one fails, then
    /// says how it went and reloads the page.
    fn background(&self, changes: Vec<(&'static str, Vec<String>)>) {
        let tab = self.tab;
        let query = self.w.upgrade().map(|w| w.get_query().to_string()).unwrap_or_default();
        std::thread::spawn(move || {
            let result = changes.iter().try_fold(String::new(), |_, (cmd, args)| run(cmd, &args.iter().map(String::as_str).collect::<Vec<_>>()));
            let _ = slint::invoke_from_event_loop(move || {
                with(|t| {
                    if let Err(e) = &result {
                        if !e.contains("cancelled") {
                            if let Some(w) = t.w.upgrade() {
                                w.set_message(e.clone().into());
                            }
                        }
                    }
                    t.load(tab, query);
                    if let (Ok(text), Some(w)) = (&result, t.w.upgrade()) {
                        if let Some(line) = text.lines().rev().find(|l| !l.trim().is_empty()) {
                            w.set_summary(line.trim().to_string().into());
                        }
                    }
                })
            });
        });
    }
}

pub fn run_app(_args: Vec<String>) -> Result<(), String> {
    let w = SoftwareWindow::new().map_err(|e| e.to_string())?;
    S.with(|s| *s.borrow_mut() = Some(Sw { w: w.as_weak(), items: Vec::new(), busy: None, tab: 0 }));
    w.on_page(|tab| {
        with(|t| {
            if let Some(w) = t.w.upgrade() {
                w.set_tab(tab);
            }
            let q = t.w.upgrade().map(|w| w.get_query().to_string()).unwrap_or_default();
            t.load(tab, q);
        })
    });
    w.on_search(|q| with(|t| t.load(0, q.trim().to_string())));
    w.on_act(|i| with(|t| t.act(i as usize)));
    w.on_drives(|i, on| with(|t| t.drives(i as usize, on)));
    w.on_refresh(|| {
        with(|t| {
            t.show("Fetching the list of apps…");
            t.background(vec![("transom", vec!["admin".into(), "flatpak".into(), "refresh".into()])]);
        })
    });
    w.on_update_all(|| {
        with(|t| {
            t.show("Updating everything…");
            t.background(update_all(&t.items));
        })
    });
    w.on_install_windows(|| {
        // Transom's Open dialog, then the same as double-clicking the file.
        std::thread::spawn(|| {
            let start = std::env::var("HOME").map(|h| format!("{h}/Downloads")).unwrap_or_default();
            let mut args = vec!["open"];
            if std::path::Path::new(&start).is_dir() {
                args.extend(["--start", start.as_str()]);
            }
            if let Ok(path) = run("transom-pick", &args) {
                let path = path.trim().to_string();
                if !path.is_empty() {
                    let _ = Command::new("transom-open").arg(&path).stdin(Stdio::null()).spawn();
                }
            }
        });
    });
    w.on_dismiss(|| with(|t| if let Some(w) = t.w.upgrade() { w.set_message("".into()) }));
    with(|t| t.load(0, String::new()));
    w.run().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appstream_lists() {
        let xml = r#"<components><component type="desktop-application"><id>org.a.Paint</id><name>Paint</name><name xml:lang="de">Malen</name><summary>Draw &amp; paint</summary><bundle type="flatpak">app/org.a.Paint/x86_64/stable</bundle></component>
<component type="runtime"><id>org.a.Platform</id><name>Platform</name><bundle type="flatpak">runtime/org.a.Platform/x86_64/1</bundle></component>
<component type="desktop-application"><id>org.b.Game.desktop</id><name>Space game</name><summary>Fly about</summary><bundle type="flatpak">app/org.b.Game/x86_64/stable</bundle></component></components>"#;
        let l = parse_list("flathub", xml);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].name, "Paint");
        assert_eq!(l[0].summary, "Draw & paint");
        assert_eq!(l[1].id, "org.b.Game");
        assert_eq!(matching(&l, "fly").len(), 1);
        assert_eq!(matching(&l, "PAINT draw")[0].id, "org.a.Paint");
        assert!(matching(&l, "paint fly").is_empty());
    }

    #[test]
    fn update_all_covers_both() {
        let item = |system| Item { kind: Kind::Flatpak { id: "a".into(), remote: "r".into(), system }, name: String::new(), detail: String::new(), scope: String::new(), action: "Update", drives: None };
        let cmds = |v: &[Item]| update_all(v).iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(cmds(&[item(true), item(false)]), ["flatpak", "transom"]);
        assert_eq!(cmds(&[item(false)]), ["flatpak"]);
        assert_eq!(cmds(&[item(true)]), ["transom"]);
        assert!(cmds(&[]).is_empty());
    }

    #[test]
    fn listing_rows() {
        let r = rows("org.a.App\tApp\t1.0\tflathub\tsystem\nNo matches found\norg.b.B\tB\t\tlocal\tuser\n");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0][1], "App");
        assert_eq!(r[1][4], "user");
    }
}
