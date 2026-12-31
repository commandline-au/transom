//! tray-item: a tray icon for the tray tests (R13, Steam's blank icon): a
//! StatusNotifierItem with an IconName found only in its own icon folder
//! (IconThemePath), no pixmap, as Steam's is.
//!   tray-item FOLDER NAME   (FOLDER/NAME.png must exist); runs until killed.

use zbus::{blocking::connection, interface};

struct Item {
    folder: String,
    name: String,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".into()
    }
    #[zbus(property)]
    fn id(&self) -> String {
        "transom-tray-test".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        "Tray test".into()
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        self.name.clone()
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> String {
        self.folder.clone()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    fn activate(&self, _x: i32, _y: i32) {}
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (folder, name) = (args.get(1).cloned().unwrap_or_default(), args.get(2).cloned().unwrap_or_default());
    let conn = connection::Builder::session().expect("session bus").serve_at("/StatusNotifierItem", Item { folder, name }).expect("serve").build().expect("connect");
    let me = conn.unique_name().map(|n| n.to_string()).unwrap_or_default();
    for _ in 0..30 {
        let r: zbus::Result<()> = conn.call_method(Some("org.kde.StatusNotifierWatcher"), "/StatusNotifierWatcher", Some("org.kde.StatusNotifierWatcher"), "RegisterStatusNotifierItem", &(me.as_str(),)).map(|_| ());
        if r.is_ok() {
            println!("TRAY-ITEM-REGISTERED");
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
