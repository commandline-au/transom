//! Clipboard history (Windows+V) and what the emoji panel puts on the
//! clipboard (R15), through wlr-data-control: the shell sees every copy,
//! whichever program made it, and can put an item back on the clipboard.
//!
//! History is off until the person turns it on in the panel (Windows does
//! the same: copied passwords shouldn't be kept unasked), and is kept in
//! memory only; pinned items are kept in
//! ~/.local/share/transom/clipboard/ until unpinned. Copies a password
//! manager marks (x-kde-passwordManagerHint) are never kept.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;

use transom_ui::reexports::client::{backend::ObjectData, backend::ObjectId, Connection, Proxy, QueueHandle};
use transom_ui::reexports::sctk::dispatch2::Dispatch2;
use transom_ui::Wl;
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self as device, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self as offer, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self as source, ZwlrDataControlSourceV1},
};

/// Unpinned items kept (Windows keeps 25).
const KEEP: usize = 25;
/// Bigger copies aren't kept (a whole file's text, a huge picture).
const MAX_TEXT: usize = 1 << 20;
const MAX_IMAGE: usize = 8 << 20;

const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    Png(Vec<u8>),
}

impl Content {
    fn types(&self) -> Vec<&'static str> {
        match self {
            Content::Text(_) => TEXT_TYPES.to_vec(),
            Content::Png(_) => vec!["image/png"],
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Content::Text(t) => t.as_bytes(),
            Content::Png(p) => p,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub content: Content,
    pub pinned: bool,
}

#[derive(Default)]
struct State {
    manager: Option<ZwlrDataControlManagerV1>,
    device: Option<ZwlrDataControlDeviceV1>,
    /// Offers announced, with their types, until a selection names one.
    offers: HashMap<ObjectId, (ZwlrDataControlOfferV1, Vec<String>)>,
    /// The clipboard's offer now (kept, to read it again).
    current: Option<(ZwlrDataControlOfferV1, Vec<String>)>,
    /// What this program put on the clipboard: its own offer, which isn't
    /// added to the history again.
    own: Option<ZwlrDataControlSourceV1>,
    expect_own: bool,
    items: Vec<Item>,
    loaded: bool,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State::default());
}

pub struct ManagerData;
pub struct DeviceData;
pub struct OfferData;
pub struct SourceData(Content);

/// Binds data control (false: the compositor doesn't offer it).
pub fn bind() -> bool {
    let Some(seat) = transom_ui::seat() else { return false };
    transom_ui::with_wayland(|_, globals, qh| {
        let Ok(m) = globals.bind::<ZwlrDataControlManagerV1, Wl, ManagerData>(qh, 1..=2, ManagerData) else { return false };
        let d = m.get_data_device(&seat, qh, DeviceData);
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.manager = Some(m);
            s.device = Some(d);
        });
        true
    })
}

fn history_on() -> bool {
    transom_ui::desktop().clipboard_history
}

fn pins_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/tmp".into());
    home.join(".local/share/transom/clipboard")
}

/// The pinned items kept from before (read once).
fn load_pins(s: &mut State) {
    if s.loaded {
        return;
    }
    s.loaded = true;
    let dir = pins_dir();
    let mut names: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("pin-")).collect();
    names.sort();
    for n in names {
        let p = dir.join(&n);
        let content = if n.ends_with(".txt") {
            std::fs::read_to_string(&p).ok().map(Content::Text)
        } else if n.ends_with(".png") {
            std::fs::read(&p).ok().map(Content::Png)
        } else {
            None
        };
        if let Some(c) = content {
            s.items.push(Item { content: c, pinned: true });
        }
    }
}

fn save_pins(items: &[Item]) {
    let dir = pins_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("pin-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    for (i, it) in items.iter().filter(|i| i.pinned).enumerate() {
        let (ext, bytes) = match &it.content {
            Content::Text(t) => ("txt", t.as_bytes()),
            Content::Png(p) => ("png", p.as_slice()),
        };
        let _ = std::fs::write(dir.join(format!("pin-{i:03}.{ext}")), bytes);
    }
}

/// The history, newest first (pinned items stay where they are).
pub fn items() -> Vec<Item> {
    S.with(|s| {
        let mut s = s.borrow_mut();
        load_pins(&mut s);
        s.items.clone()
    })
}

fn add(content: Content) {
    if !history_on() {
        return;
    }
    // What was copied is never logged, only that it was kept.
    let kind = if matches!(content, Content::Text(_)) { "text" } else { "a picture" };
    S.with(|s| {
        let mut s = s.borrow_mut();
        load_pins(&mut s);
        let pinned = s.items.iter().position(|i| i.content == content).map(|i| s.items.remove(i).pinned).unwrap_or(false);
        s.items.insert(0, Item { content, pinned });
        // Only unpinned items beyond KEEP go.
        let mut unpinned = 0;
        s.items.retain(|i| {
            if i.pinned {
                return true;
            }
            unpinned += 1;
            unpinned <= KEEP
        });
        eprintln!("clipboard history: kept a copy ({kind}); {} items", s.items.len());
    });
}

pub fn pin(i: usize) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(it) = s.items.get_mut(i) {
            it.pinned = !it.pinned;
        }
        save_pins(&s.items);
    });
}

pub fn delete(i: usize) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        if i < s.items.len() {
            let was_pinned = s.items.remove(i).pinned;
            if was_pinned {
                save_pins(&s.items);
            }
        }
    });
}

/// Clear all: pinned items stay, as on Windows.
pub fn clear() {
    S.with(|s| s.borrow_mut().items.retain(|i| i.pinned));
}

/// History turned off: what was kept (not pinned) goes.
pub fn forget_unpinned() {
    clear();
}

/// Puts an item (or an emoji's text) on the clipboard, as this program's own.
pub fn set(content: Content) {
    transom_ui::with_wayland(|conn, _, qh| {
        S.with(|s| {
            let mut s = s.borrow_mut();
            let (Some(m), Some(d)) = (s.manager.clone(), s.device.clone()) else { return };
            let types = content.types();
            let src = m.create_data_source(qh, SourceData(content));
            for t in types {
                src.offer(t.to_string());
            }
            d.set_selection(Some(&src));
            if let Some(old) = s.own.replace(src) {
                old.destroy();
            }
            s.expect_own = true;
        });
        let _ = conn.flush();
    });
}

/// Reads the clipboard as it is now (for putting it back after an emoji
/// went through it), then calls `done` on the main thread.
pub fn read_current(done: impl FnOnce(Option<Content>) + Send + 'static) {
    let cur = S.with(|s| s.borrow().current.clone());
    let Some((offer, types)) = cur else {
        done(None);
        return;
    };
    read_offer(&offer, &types, done);
}

/// What the person sees for an item: its first line, or "Picture".
pub fn summary(c: &Content) -> String {
    match c {
        Content::Text(t) => {
            let t = t.trim();
            let first: String = t.lines().take(3).collect::<Vec<_>>().join(" ⏎ ");
            if first.chars().count() > 160 { format!("{}…", first.chars().take(160).collect::<String>()) } else { first }
        }
        Content::Png(_) => "Picture".into(),
    }
}

fn pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    Some(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// The best type to read: text first, then a PNG picture.
fn pick_type(types: &[String]) -> Option<String> {
    if types.iter().any(|t| t == "x-kde-passwordManagerHint") {
        return None;
    }
    TEXT_TYPES.iter().find(|t| types.iter().any(|x| x == *t)).map(|t| t.to_string()).or_else(|| types.iter().find(|t| *t == "image/png").cloned())
}

fn read_offer(offer: &ZwlrDataControlOfferV1, types: &[String], done: impl FnOnce(Option<Content>) + Send + 'static) {
    let Some(ty) = pick_type(types) else {
        done(None);
        return;
    };
    let Some((r, w)) = pipe() else {
        done(None);
        return;
    };
    offer.receive(ty.clone(), w.as_fd());
    drop(w);
    transom_ui::with_wayland(|conn, _, _| {
        let _ = conn.flush();
    });
    let image = ty == "image/png";
    std::thread::spawn(move || {
        let mut f = std::fs::File::from(r);
        let limit = if image { MAX_IMAGE } else { MAX_TEXT };
        let mut buf = Vec::new();
        // A program that never writes would keep this thread; it ends when
        // the program closes its end, as every one does.
        let ok = Read::take(&mut f, limit as u64 + 1).read_to_end(&mut buf).is_ok() && buf.len() <= limit && !buf.is_empty();
        let content = ok.then(|| if image { Some(Content::Png(buf)) } else { String::from_utf8(buf).ok().filter(|t| !t.trim().is_empty()).map(Content::Text) }).flatten();
        let _ = slint::invoke_from_event_loop(move || done(content));
    });
}

impl Dispatch2<ZwlrDataControlManagerV1, Wl> for ManagerData {
    fn event(&self, _: &mut Wl, _: &ZwlrDataControlManagerV1, _: wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::Event, _: &Connection, _: &QueueHandle<Wl>) {}
}

impl Dispatch2<ZwlrDataControlDeviceV1, Wl> for DeviceData {
    fn event(&self, _: &mut Wl, _: &ZwlrDataControlDeviceV1, event: device::Event, _: &Connection, _: &QueueHandle<Wl>) {
        match event {
            device::Event::DataOffer { id } => S.with(|s| {
                s.borrow_mut().offers.insert(id.id(), (id, Vec::new()));
            }),
            device::Event::Selection { id } => {
                let (new, own) = S.with(|s| {
                    let mut s = s.borrow_mut();
                    let new = id.and_then(|o| s.offers.remove(&o.id()));
                    if let Some((old, _)) = s.current.take() {
                        old.destroy();
                    }
                    s.current = new.clone();
                    let own = std::mem::take(&mut s.expect_own);
                    (new, own)
                });
                if let Some((offer, types)) = new {
                    if !own && history_on() {
                        read_offer(&offer, &types, |c| {
                            if let Some(c) = c {
                                add(c);
                                super::clipboard_changed();
                            }
                        });
                    }
                }
            }
            device::Event::PrimarySelection { id } => {
                // Not kept: the primary selection is what is highlighted.
                if let Some(o) = id {
                    S.with(|s| s.borrow_mut().offers.remove(&o.id()));
                    o.destroy();
                }
            }
            device::Event::Finished => S.with(|s| {
                let mut s = s.borrow_mut();
                s.device = None;
            }),
            _ => {}
        }
    }

    fn event_created_child(_opcode: u16, qh: &QueueHandle<Wl>) -> Arc<dyn ObjectData> {
        qh.make_data::<ZwlrDataControlOfferV1, OfferData>(OfferData)
    }
}

impl Dispatch2<ZwlrDataControlOfferV1, Wl> for OfferData {
    fn event(&self, _: &mut Wl, o: &ZwlrDataControlOfferV1, event: offer::Event, _: &Connection, _: &QueueHandle<Wl>) {
        if let offer::Event::Offer { mime_type } = event {
            S.with(|s| {
                if let Some((_, types)) = s.borrow_mut().offers.get_mut(&o.id()) {
                    types.push(mime_type);
                }
            });
        }
    }
}

impl Dispatch2<ZwlrDataControlSourceV1, Wl> for SourceData {
    fn event(&self, _: &mut Wl, src: &ZwlrDataControlSourceV1, event: source::Event, _: &Connection, _: &QueueHandle<Wl>) {
        match event {
            source::Event::Send { fd, .. } => {
                let bytes = self.0.bytes().to_vec();
                std::thread::spawn(move || {
                    let mut f = std::fs::File::from(fd);
                    let _ = f.write_all(&bytes);
                });
            }
            source::Event::Cancelled => {
                S.with(|s| {
                    let mut s = s.borrow_mut();
                    if s.own.as_ref().is_some_and(|o| o.id() == src.id()) {
                        s.own = None;
                    }
                });
                src.destroy();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_before_pictures_and_no_passwords() {
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_type(&t(&["image/png", "text/plain"])).as_deref(), Some("text/plain"));
        assert_eq!(pick_type(&t(&["image/png"])).as_deref(), Some("image/png"));
        assert_eq!(pick_type(&t(&["text/plain", "x-kde-passwordManagerHint"])), None);
        assert_eq!(pick_type(&t(&["application/x-thing"])), None);
    }

    #[test]
    fn summaries() {
        assert_eq!(summary(&Content::Text("  one\ntwo\nthree\nfour ".into())), "one ⏎ two ⏎ three");
        assert_eq!(summary(&Content::Png(vec![1])), "Picture");
    }
}
