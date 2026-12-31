//! Other programs' tray icons (StatusNotifierItem, used by Steam, Discord
//! and most Linux apps), shown at the right of the taskbar.
//!
//! The shell is both the watcher (programs register with it) and the host
//! (it shows them). An icon's menu comes over com.canonical.dbusmenu.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, Proxy};
use zbus::interface;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Structure, Value};

/// One tray icon, as the shell needs it.
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// "bus-name/object/path", the item's identity.
    pub key: String,
    pub title: String,
    pub icon_name: String,
    /// The program's own icon folder (IconThemePath), looked in first for
    /// `icon_name`: Steam keeps its tray icons there.
    pub icon_theme_path: String,
    /// Width, height and RGBA bytes.
    pub pixmap: Option<(u32, u32, Vec<u8>)>,
    pub menu: Option<String>,
    pub passive: bool,
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
}

type Shared = Arc<Mutex<Vec<String>>>;

struct Watcher {
    items: Shared,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(&self, service: String, #[zbus(header)] hdr: Header<'_>, #[zbus(signal_emitter)] em: SignalEmitter<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        // Programs give either their bus name or an object path.
        let key = if service.starts_with('/') { format!("{sender}{service}") } else { format!("{service}/StatusNotifierItem") };
        {
            let mut v = self.items.lock().unwrap();
            if v.contains(&key) {
                return;
            }
            v.push(key.clone());
        }
        let _ = Self::status_notifier_item_registered(&em, &key).await;
        let k = key.clone();
        std::thread::spawn(move || watch_item(k));
    }

    fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap().clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(em: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(em: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
}

static ITEMS: Mutex<Option<Shared>> = Mutex::new(None);
static CONN: Mutex<Option<Connection>> = Mutex::new(None);

fn conn() -> Option<Connection> {
    CONN.lock().unwrap().clone()
}

/// Becomes the session's tray. False without a session bus.
pub fn start() -> bool {
    let items: Shared = Arc::default();
    let Ok(b) = zbus::blocking::connection::Builder::session() else { return false };
    let Ok(b) = b.serve_at("/StatusNotifierWatcher", Watcher { items: items.clone() }) else { return false };
    let Ok(c) = b.build() else { return false };
    if c.request_name("org.kde.StatusNotifierWatcher").is_err() {
        return false;
    }
    *ITEMS.lock().unwrap() = Some(items.clone());
    *CONN.lock().unwrap() = Some(c.clone());
    // Programs that quit without saying so: their bus name goes away.
    std::thread::spawn(move || {
        let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&c) else { return };
        let Ok(changes) = dbus.receive_name_owner_changed() else { return };
        for ch in changes {
            let Ok(args) = ch.args() else { continue };
            if args.new_owner().is_none() {
                let name = args.name().to_string();
                let gone: Vec<String> = {
                    let mut v = items.lock().unwrap();
                    let gone = v.iter().filter(|k| k.starts_with(&format!("{name}/"))).cloned().collect();
                    v.retain(|k| !k.starts_with(&format!("{name}/")));
                    gone
                };
                for k in gone {
                    let _ = slint::invoke_from_event_loop(move || super::tray_removed(&k));
                }
            }
        }
    });
    true
}

fn split(key: &str) -> (&str, &str) {
    match key.find('/') {
        Some(i) => (&key[..i], &key[i..]),
        None => (key, "/StatusNotifierItem"),
    }
}

/// Whether a program still has this tray icon registered.
pub fn is_registered(key: &str) -> bool {
    ITEMS.lock().unwrap().as_ref().is_some_and(|i| i.lock().unwrap().iter().any(|k| k == key))
}

fn proxy<'a>(c: &'a Connection, key: &'a str) -> Option<Proxy<'a>> {
    let (bus, path) = split(key);
    Proxy::new(c, bus.to_string(), path.to_string(), "org.kde.StatusNotifierItem").ok()
}

/// Reads an item now, and again whenever it says its icon or title changed.
fn watch_item(key: String) {
    let Some(c) = conn() else { return };
    let send = |c: &Connection, key: &str| {
        let item = read(c, key);
        // Nothing could be read (the program went while it was being
        // read): no blank icon.
        if item.title.is_empty() && item.icon_name.is_empty() && item.pixmap.is_none() {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || super::tray_changed(item));
    };
    send(&c, &key);
    let Some(p) = proxy(&c, &key) else { return };
    let Ok(signals) = p.receive_all_signals() else { return };
    for m in signals {
        let member = m.header().member().map(|m| m.to_string()).unwrap_or_default();
        if member.starts_with("New") {
            send(&c, &key);
        }
        if !ITEMS.lock().unwrap().as_ref().is_some_and(|i| i.lock().unwrap().contains(&key)) {
            break;
        }
    }
}

fn read(c: &Connection, key: &str) -> Item {
    let mut it = Item { key: key.to_string(), ..Item::default() };
    let Some(p) = proxy(c, key) else { return it };
    it.title = p.get_property::<String>("Title").unwrap_or_default();
    it.icon_name = p.get_property::<String>("IconName").unwrap_or_default();
    it.icon_theme_path = p.get_property::<String>("IconThemePath").unwrap_or_default();
    it.passive = p.get_property::<String>("Status").is_ok_and(|s| s == "Passive");
    it.menu = p.get_property::<OwnedObjectPath>("Menu").ok().map(|m| m.to_string()).filter(|m| m != "/");
    if let Ok(pixmaps) = p.get_property::<Vec<(i32, i32, Vec<u8>)>>("IconPixmap") {
        // The size nearest 24 pixels (none over 256: a program's huge size
        // overflowed the check and crashed the taskbar); ARGB in network
        // order becomes RGBA.
        if let Some((w, h, data)) = pixmaps.into_iter().filter(|(w, h, d)| (1..=256).contains(w) && (1..=256).contains(h) && d.len() == (*w as usize) * (*h as usize) * 4).min_by_key(|(w, _, _)| (w - 24).abs()) {
            let rgba = data.chunks_exact(4).flat_map(|p| [p[1], p[2], p[3], p[0]]).collect();
            it.pixmap = Some((w as u32, h as u32, rgba));
        }
    }
    it
}

/// An icon named by a tray item in its own folder (IconThemePath): the
/// file itself there, or in a theme laid out under it (sizes nearest the
/// taskbar's first).
pub fn own_icon(folder: &str, name: &str) -> Option<std::path::PathBuf> {
    if folder.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    let root = std::path::Path::new(folder);
    for ext in ["png", "svg"] {
        let f = root.join(format!("{name}.{ext}"));
        if f.is_file() {
            return Some(f);
        }
    }
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    let mut dirs = vec![(root.to_path_buf(), 0)];
    while let Some((d, depth)) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten().take(500) {
            let p = e.path();
            if p.is_dir() && depth < 4 {
                dirs.push((p, depth + 1));
            } else if p.file_stem().is_some_and(|s| s == name) && p.extension().is_some_and(|x| x == "png" || x == "svg") {
                found.push(p);
            }
        }
    }
    let rank = |p: &std::path::Path| {
        let s = p.to_string_lossy();
        ["/24x24/", "/22x22/", "/32x32/", "/scalable/", "/48x48/", "/16x16/"].iter().position(|k| s.contains(k)).unwrap_or(9)
    };
    found.sort_by_key(|p| rank(p));
    found.into_iter().next()
}

/// A left click: the program's main action. Run off the UI thread, as
/// programs can be slow to answer.
pub fn activate(key: &str, x: i32, y: i32) {
    let key = key.to_string();
    std::thread::spawn(move || {
        if let Some(c) = conn() {
            if let Some(p) = proxy(&c, &key) {
                let _: Result<(), _> = p.call("Activate", &(x, y));
            }
        }
    });
}

/// Asks the program to show its own menu (for items without dbusmenu).
pub fn context_menu(key: &str, x: i32, y: i32) {
    let key = key.to_string();
    std::thread::spawn(move || {
        if let Some(c) = conn() {
            if let Some(p) = proxy(&c, &key) {
                let _: Result<(), _> = p.call("ContextMenu", &(x, y));
            }
        }
    });
}

/// The item's menu (top level only), fetched off the UI thread.
pub fn fetch_menu(key: &str, path: &str) {
    let (key, path) = (key.to_string(), path.to_string());
    std::thread::spawn(move || {
        let Some(c) = conn() else { return };
        let (bus, _) = split(&key);
        let Ok(p) = Proxy::new(&c, bus.to_string(), path.clone(), "com.canonical.dbusmenu") else { return };
        let _: Result<bool, _> = p.call("AboutToShow", &(0i32,));
        let reply: Result<(u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>)), _> = p.call("GetLayout", &(0i32, 1i32, Vec::<String>::new()));
        let Ok((_, (_, _, children))) = reply else { return };
        let items: Vec<MenuItem> = children.iter().filter_map(|v| parse_item(v)).collect();
        let _ = slint::invoke_from_event_loop(move || super::tray_menu(key, path, items));
    });
}

fn parse_item(v: &OwnedValue) -> Option<MenuItem> {
    let s: Structure = Structure::try_from(Value::try_from(v).ok()?).ok()?;
    let f = s.fields();
    let id = i32::try_from(f.first()?).ok()?;
    let mut props: HashMap<String, OwnedValue> = HashMap::new();
    if let Value::Dict(d) = f.get(1)? {
        for (k, v) in d.iter() {
            let (Value::Str(k), v) = (k, v) else { continue };
            // Values arrive wrapped in variants.
            let v = match v {
                Value::Value(inner) => inner.as_ref(),
                other => other,
            };
            if let Ok(o) = v.try_to_owned() {
                props.insert(k.to_string(), o);
            }
        }
    }
    let flag = |k: &str, default: bool| props.get(k).and_then(|v| bool::try_from(v.try_clone().ok()?).ok()).unwrap_or(default);
    let text = |k: &str| props.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
    if !flag("visible", true) {
        return None;
    }
    let separator = text("type") == "separator";
    // A single underscore marks the access key; a double one is a real underscore.
    let label = text("label").replace("__", "\u{0}").replace('_', "").replace('\u{0}', "_");
    Some(MenuItem { id, label, enabled: flag("enabled", true), separator })
}

/// A menu entry was chosen.
pub fn menu_clicked(key: &str, path: &str, id: i32) {
    let (key, path) = (key.to_string(), path.to_string());
    std::thread::spawn(move || {
        let Some(c) = conn() else { return };
        let (bus, _) = split(&key);
        if let Ok(p) = Proxy::new(&c, bus.to_string(), path, "com.canonical.dbusmenu") {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
            let _: Result<(), _> = p.call("Event", &(id, "clicked", Value::from(0i32), now));
        }
    });
}
