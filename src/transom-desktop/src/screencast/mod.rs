//! transom-portal's screen sharing and screenshots (docs/screen-sharing.md):
//! the xdg-desktop-portal backends org.freedesktop.impl.portal.ScreenCast
//! and org.freedesktop.impl.portal.Screenshot.
//!
//! The apps' side is the standard one: Chromium (Jalousie), OBS, Zoom,
//! Teams' app and Flatpak apps ask xdg-desktop-portal, which asks here.
//! Every Start and every Screenshot shows the compositor's own picker
//! (transom_capture_v1): nothing is remembered between shares (no
//! restore tokens, persist_mode is always 0), so an app can't share again
//! without the person choosing again.
//!
//! A share is a PipeWire stream made by the capture thread (capture.rs);
//! xdg-desktop-portal then gives the app a PipeWire connection that can
//! see only that stream's node (its OpenPipeWireRemote).

pub mod capture;
pub mod formats;
pub mod probe;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use zbus::interface;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use capture::{Capture, Command, PickAnswer};
use formats::Selection;

type Answer = (u32, HashMap<String, OwnedValue>);

fn ov(v: Value<'_>) -> OwnedValue {
    v.try_to_owned().expect("plain values convert")
}

fn cancelled() -> Answer {
    (1, HashMap::new())
}

fn failed() -> Answer {
    (2, HashMap::new())
}

/// One portal session (an app's share, until it closes it).
#[derive(Debug, Default)]
struct SessionState {
    app_id: String,
    selection: Selection,
    streams: Vec<u64>,
    started: bool,
}

/// The sessions by object path, the capture thread and the bus.
#[derive(Default)]
struct Shared {
    sessions: Mutex<HashMap<String, SessionState>>,
    capture: OnceLock<Result<Capture, String>>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
static BUS: OnceLock<zbus::blocking::Connection> = OnceLock::new();

fn shared() -> Arc<Shared> {
    SHARED.get_or_init(|| Arc::new(Shared::default())).clone()
}

/// The capture thread, started at the first share or screenshot.
fn capture() -> Result<Capture, String> {
    let s = shared();
    s.capture.get_or_init(|| Capture::start(stream_ended)).clone()
}

/// A stream ended by itself (Stop on the taskbar, the window closed): its
/// session ends once all its streams have, and the app is told (Closed).
fn stream_ended(id: u64) {
    let s = shared();
    let done: Vec<String> = {
        let mut map = s.sessions.lock().unwrap();
        for st in map.values_mut() {
            st.streams.retain(|x| *x != id);
        }
        map.iter().filter(|(_, st)| st.started && st.streams.is_empty()).map(|(k, _)| k.clone()).collect()
    };
    for path in done {
        close_session(&path, true);
    }
}

fn close_session(path: &str, tell_app: bool) {
    let s = shared();
    let st = s.sessions.lock().unwrap().remove(path);
    if let (Some(st), Ok(c)) = (st, capture()) {
        for id in st.streams {
            c.send(Command::Stop { id });
        }
    }
    if let Some(bus) = BUS.get() {
        if tell_app {
            // The backend's Closed has no arguments (the app's has a
            // dictionary): with one, xdg-desktop-portal dropped it as the
            // wrong type and the app never heard (the taskbar's Stop left
            // it waiting, seen in the VM).
            let _ = bus.emit_signal(None::<&str>, path, "org.freedesktop.impl.portal.Session", "Closed", &());
        }
        let _ = bus.object_server().remove::<Session, _>(path);
    }
}

/// An app's name for the picker's heading, from its desktop file (a
/// Flatpak app's id, as the portal gives it); empty when unknown (the
/// picker then says "An app").
pub fn app_name(app_id: &str) -> String {
    if app_id.is_empty() {
        return String::new();
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs = [format!("{home}/.local/share/flatpak/exports/share/applications"), "/var/lib/flatpak/exports/share/applications".to_string(), format!("{home}/.local/share/applications"), "/usr/share/applications".to_string()];
    for d in dirs {
        if let Ok(text) = std::fs::read_to_string(format!("{d}/{app_id}.desktop")) {
            if let Some(n) = desktop_name(&text) {
                return n;
            }
        }
    }
    app_id.to_string()
}

/// The Name= of a desktop file's [Desktop Entry].
pub fn desktop_name(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some(v) = l.strip_prefix("Name=") {
                return Some(v.trim().to_string()).filter(|v| !v.is_empty());
            }
        }
    }
    None
}

/// Asks the compositor's picker; waits without holding up the bus.
async fn pick(app: String, purpose: u32, kinds: u32, flags: u32) -> PickAnswer {
    let c = match capture() {
        Ok(c) => c,
        Err(e) => return PickAnswer::Failed(e),
    };
    let (tx, rx) = async_channel::bounded(1);
    c.send(Command::Pick { app, purpose, kinds, flags, reply: tx });
    rx.recv().await.unwrap_or(PickAnswer::Failed("the capture thread stopped".into()))
}

pub struct ScreenCast;

#[interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl ScreenCast {
    async fn create_session(&self, _handle: OwnedObjectPath, session_handle: OwnedObjectPath, app_id: String, _options: HashMap<String, OwnedValue>, #[zbus(object_server)] server: &zbus::ObjectServer) -> Answer {
        let path = session_handle.to_string();
        if server.at(session_handle.as_ref(), Session { path: path.clone() }).await.is_err() {
            return failed();
        }
        shared().sessions.lock().unwrap().insert(path.clone(), SessionState { app_id, ..Default::default() });
        let mut r = HashMap::new();
        r.insert("session_id".to_string(), ov(Value::from(path)));
        (0, r)
    }

    async fn select_sources(&self, _handle: OwnedObjectPath, session_handle: OwnedObjectPath, _app_id: String, options: HashMap<String, OwnedValue>) -> Answer {
        let s = shared();
        let mut map = s.sessions.lock().unwrap();
        let Some(st) = map.get_mut(session_handle.as_str()) else { return failed() };
        if st.started {
            return failed();
        }
        st.selection = formats::selection(&options);
        (0, HashMap::new())
    }

    async fn start(&self, _handle: OwnedObjectPath, session_handle: OwnedObjectPath, _app_id: String, _parent_window: String, _options: HashMap<String, OwnedValue>) -> Answer {
        let path = session_handle.to_string();
        let (app_id, sel) = {
            let s = shared();
            let map = s.sessions.lock().unwrap();
            let Some(st) = map.get(&path) else { return failed() };
            if st.started {
                return failed();
            }
            (st.app_id.clone(), st.selection.clone())
        };
        let flags = if sel.multiple { 1 } else { 0 };
        let chosen = match pick(app_name(&app_id), 0, formats::picker_kinds(sel.types), flags).await {
            PickAnswer::Sources(v) if !v.is_empty() => v,
            PickAnswer::Failed(e) => {
                eprintln!("transom-portal: screen sharing: {e}");
                return failed();
            }
            _ => return cancelled(),
        };
        let Ok(c) = capture() else { return failed() };
        let mut streams: Vec<(u32, HashMap<String, OwnedValue>)> = Vec::new();
        let mut ids = Vec::new();
        for ch in chosen {
            let (tx, rx) = async_channel::bounded(1);
            c.send(Command::Start { token: ch.token, cursors: sel.cursor == formats::CURSOR_EMBEDDED, app_id: app_id.clone(), reply: tx });
            match rx.recv().await {
                Ok(Ok(info)) => {
                    let mut p = HashMap::new();
                    p.insert("position".to_string(), ov(Value::from((ch.rect.0, ch.rect.1))));
                    p.insert("size".to_string(), ov(Value::from((ch.rect.2, ch.rect.3))));
                    p.insert("source_type".to_string(), ov(Value::U32(formats::source_type(ch.kind))));
                    p.insert("id".to_string(), ov(Value::from(info.id.to_string())));
                    streams.push((info.node_id, p));
                    ids.push(info.id);
                }
                Ok(Err(e)) => eprintln!("transom-portal: a stream didn't start: {e}"),
                Err(_) => {}
            }
        }
        if streams.is_empty() {
            return failed();
        }
        {
            let s = shared();
            let mut map = s.sessions.lock().unwrap();
            match map.get_mut(&path) {
                Some(st) => {
                    st.streams = ids;
                    st.started = true;
                }
                None => {
                    // Closed while the picker showed.
                    drop(map);
                    for id in ids {
                        c.send(Command::Stop { id });
                    }
                    return cancelled();
                }
            }
        }
        let mut r = HashMap::new();
        r.insert("streams".to_string(), ov(Value::from(streams)));
        // Nothing is remembered: the next share asks again.
        r.insert("persist_mode".to_string(), ov(Value::U32(0)));
        (0, r)
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        formats::SOURCE_MONITOR | formats::SOURCE_WINDOW
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        formats::CURSOR_HIDDEN | formats::CURSOR_EMBEDDED
    }

    // xdg-desktop-portal reads the backends' "version" in lower case
    // (zbus would name it "Version").
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        5
    }
}

/// org.freedesktop.impl.portal.Session at each session's path.
pub struct Session {
    path: String,
}

#[interface(name = "org.freedesktop.impl.portal.Session")]
impl Session {
    async fn close(&self) {
        let path = self.path.clone();
        // Not from inside the object's own call: the removal waits on it.
        std::thread::spawn(move || close_session(&path, false));
    }

    // xdg-desktop-portal reads the backends' "version" in lower case
    // (zbus would name it "Version").
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

pub struct Screenshot;

#[interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl Screenshot {
    async fn screenshot(&self, _handle: OwnedObjectPath, app_id: String, _parent_window: String, _options: HashMap<String, OwnedValue>) -> Answer {
        // Always on the snip view, interactive or not: no app takes a
        // picture of the screen without the person choosing it.
        let token = match pick(app_name(&app_id), 1, 7, 0).await {
            PickAnswer::Sources(v) if !v.is_empty() => v[0].token,
            PickAnswer::Failed(e) => {
                eprintln!("transom-portal: screenshot: {e}");
                return failed();
            }
            _ => return cancelled(),
        };
        let Ok(c) = capture() else { return failed() };
        let (tx, rx) = async_channel::bounded(1);
        c.send(Command::Shot { token, reply: tx });
        let shot = match rx.recv().await {
            Ok(Ok(s)) => s,
            _ => return failed(),
        };
        let path = formats::screenshot_path(&formats::screenshots_dir());
        let Some(img) = image::RgbaImage::from_raw(shot.width, shot.height, shot.rgba) else { return failed() };
        if img.save_with_format(&path, image::ImageFormat::Png).is_err() {
            return failed();
        }
        let uri = format!("file://{}", path.to_string_lossy().split('/').map(crate::portal::percent).collect::<Vec<_>>().join("/"));
        let mut r = HashMap::new();
        r.insert("uri".to_string(), ov(Value::from(uri)));
        (0, r)
    }

    async fn pick_color(&self, _handle: OwnedObjectPath, app_id: String, _parent_window: String, _options: HashMap<String, OwnedValue>) -> Answer {
        match pick(app_name(&app_id), 2, 4, 0).await {
            PickAnswer::Color(r, g, b) => {
                let mut m = HashMap::new();
                m.insert("color".to_string(), ov(Value::from((r as f64 / 65535.0, g as f64 / 65535.0, b as f64 / 65535.0))));
                (0, m)
            }
            PickAnswer::Failed(_) => failed(),
            _ => cancelled(),
        }
    }

    /// Version 1, not 2: from version 2 on, xdg-desktop-portal first puts
    /// a non-interactive request to an Access question and keeps the
    /// answer in its permission store ("remembered"); Transom's snip view
    /// is shown for every request anyway, so that question would only be
    /// asked twice, and remembered. (PickColor isn't tied to the version.)
    // xdg-desktop-portal reads the backends' "version" in lower case
    // (zbus would name it "Version").
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

/// Keeps the bus for signals sent from the capture thread's callbacks.
pub fn set_bus(conn: &zbus::blocking::Connection) {
    let _ = BUS.set(conn.clone());
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_from_desktop_files() {
        let t = "[Desktop Entry]\nType=Application\nName=OBS Studio\nName[de]=OBS\n[Desktop Action x]\nName=Other\n";
        assert_eq!(super::desktop_name(t).as_deref(), Some("OBS Studio"));
        assert_eq!(super::desktop_name("[Other]\nName=x\n"), None);
        assert_eq!(super::app_name(""), "");
        assert_eq!(super::app_name("org.example.NotInstalled"), "org.example.NotInstalled");
    }
}
