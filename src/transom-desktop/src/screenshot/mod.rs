//! transom-screenshot: what happens to a screenshot after the compositor
//! took it (docs/screen-sharing.md, "The screenshot tool").
//!
//! - `transom-screenshot save --kind screen|snip --width W --height H
//!   --stride S --fd 3`: started by the compositor after Print Screen or a
//!   snip, with the pixels (RGBA) in a sealed memory file on descriptor 3.
//!   Saves the picture in Pictures\Screenshots ("Screenshot 2026-12-02
//!   143015.png"), puts it on the clipboard and shows a notification;
//!   clicking it opens the markup window. It then stays (a few hundred KB
//!   plus the PNG) while it holds the clipboard, as wl-copy does.
//! - `transom-screenshot clip --fd 3`: holds PNG bytes on the clipboard
//!   (the markup window's Copy, which may close before the paste).
//! - `transom-screenshot edit FILE`: the markup window.
//!
//! The clipboard is set through wlr-data-control, which needs no window
//! with the keyboard.

pub mod markup;

use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use crate::screencast::formats;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Reads an RGBA picture from a descriptor.
fn read_picture(fd: i32, w: u32, h: u32, stride: u32) -> Result<image::RgbaImage, String> {
    if w == 0 || h == 0 || stride < w * 4 {
        return Err("bad picture size".into());
    }
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    // From the start, wherever the compositor left the file's offset.
    use std::io::Seek;
    let _ = f.seek(std::io::SeekFrom::Start(0));
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() < (stride * (h - 1) + w * 4) as usize {
        return Err("the picture is short".into());
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&data[y * stride as usize..y * stride as usize + w as usize * 4]);
    }
    image::RgbaImage::from_raw(w, h, out).ok_or_else(|| "bad picture".into())
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("save") => {
            let kind = arg(&args, "--kind").unwrap_or_else(|| "screen".into());
            let w: u32 = arg(&args, "--width").and_then(|v| v.parse().ok()).unwrap_or(0);
            let h: u32 = arg(&args, "--height").and_then(|v| v.parse().ok()).unwrap_or(0);
            let stride: u32 = arg(&args, "--stride").and_then(|v| v.parse().ok()).unwrap_or(w * 4);
            let fd: i32 = arg(&args, "--fd").and_then(|v| v.parse().ok()).unwrap_or(3);
            let img = read_picture(fd, w, h, stride)?;
            let png = markup::png(&img)?;
            let path = formats::screenshot_path(&formats::screenshots_dir());
            std::fs::write(&path, &png).map_err(|e| format!("{}: {e}", path.display()))?;
            let summary = if kind == "snip" { "Snip copied to the clipboard" } else { "Screenshot copied to the clipboard" };
            let notice = std::thread::spawn({
                let path = path.clone();
                move || notify(summary, &path)
            });
            if let Err(e) = hold_clipboard(Arc::new(png)) {
                eprintln!("transom-screenshot: clipboard: {e}");
            }
            // The notification's click still opens the markup window for a
            // while after the clipboard moved on.
            let _ = notice.join();
            Ok(())
        }
        Some("clip") => {
            let fd: i32 = arg(&args, "--fd").and_then(|v| v.parse().ok()).unwrap_or(3);
            let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
            let mut png = Vec::new();
            f.read_to_end(&mut png).map_err(|e| e.to_string())?;
            hold_clipboard(Arc::new(png))
        }
        Some("edit") => {
            // --picture: from Photos' Mark up (R16), saved beside the picture.
            let file = args.get(1).ok_or("usage: transom-screenshot edit FILE [--picture]")?;
            crate::screenshot_window::run(PathBuf::from(file), args.get(2).is_some_and(|a| a == "--picture"))
        }
        _ => Err("usage: transom-screenshot save|clip|edit ...".into()),
    }
}

/// The notification; its click opens the markup window. Returns when it
/// is closed, clicked, or after ten minutes.
fn notify(summary: &str, path: &Path) {
    let Ok(conn) = zbus::blocking::Connection::session() else { return };
    let hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> = std::collections::HashMap::new();
    let body = "Saved in Pictures\\Screenshots. Select to mark up and share.";
    let Ok(reply) = conn.call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify", &("Snipping Tool", 0u32, "", summary, body, vec!["default", "Mark up"], hints, 8000i32)) else { return };
    let Ok(id) = reply.body().deserialize::<u32>() else { return };
    let Ok(proxy) = zbus::blocking::Proxy::new(&conn, "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications") else { return };
    let Ok(signals) = proxy.receive_all_signals() else { return };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    for m in signals {
        if std::time::Instant::now() > deadline {
            break;
        }
        let member = m.header().member().map(|n| n.to_string()).unwrap_or_default();
        match member.as_str() {
            "ActionInvoked" => {
                if let Ok((nid, _key)) = m.body().deserialize::<(u32, String)>() {
                    if nid == id {
                        open_markup(path);
                        break;
                    }
                }
            }
            "NotificationClosed" => {
                if let Ok((nid, _)) = m.body().deserialize::<(u32, u32)>() {
                    if nid == id {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Starts the markup window on a file, detached.
pub fn open_markup(path: &Path) {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("transom-screenshot");
    c.arg("edit").arg(path).stdin(std::process::Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let _ = c.spawn();
}

/// Starts `transom-screenshot clip` holding these PNG bytes.
pub fn copy_png(png: &[u8]) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    let fd = unsafe { libc::memfd_create(c"transom-screenshot".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err("no memory file".into());
    }
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    f.write_all(png).map_err(|e| e.to_string())?;
    use std::io::Seek;
    f.seek(std::io::SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let raw = f.as_raw_fd();
    let mut c = std::process::Command::new("transom-screenshot");
    c.args(["clip", "--fd", "3"]).stdin(std::process::Stdio::null());
    unsafe {
        c.pre_exec(move || {
            libc::setsid();
            if libc::dup2(raw, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    c.spawn().map_err(|e| e.to_string())?;
    Ok(())
}

struct Clip {
    png: Arc<Vec<u8>>,
    done: bool,
}

/// Offers `png` as image/png on the clipboard until something else is
/// copied.
fn hold_clipboard(png: Arc<Vec<u8>>) -> Result<(), String> {
    for (k, v) in transom_ui::session_env() {
        if std::env::var_os(&k).is_none() {
            unsafe { std::env::set_var(k, v) };
        }
    }
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) = registry_queue_init::<Clip>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=1, ()).map_err(|_| "no seat")?;
    let mgr: ZwlrDataControlManagerV1 = globals.bind(&qh, 1..=2, ()).map_err(|_| "no data control")?;
    let device = mgr.get_data_device(&seat, &qh, ());
    let source = mgr.create_data_source(&qh, ());
    source.offer("image/png".into());
    device.set_selection(Some(&source));
    let mut st = Clip { png, done: false };
    while !st.done {
        queue.blocking_dispatch(&mut st).map_err(|e| e.to_string())?;
    }
    source.destroy();
    device.destroy();
    let _ = conn.flush();
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for Clip {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
wayland_client::delegate_noop!(Clip: ignore WlSeat);
wayland_client::delegate_noop!(Clip: ZwlrDataControlManagerV1);
wayland_client::delegate_noop!(Clip: ignore ZwlrDataControlOfferV1);

impl Dispatch<ZwlrDataControlDeviceV1, ()> for Clip {
    fn event(_: &mut Self, _: &ZwlrDataControlDeviceV1, event: zwlr_data_control_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // Offers of other programs' selections are destroyed unread.
        if let zwlr_data_control_device_v1::Event::DataOffer { id } = event {
            id.destroy();
        }
    }
    wayland_client::event_created_child!(Clip, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for Clip {
    fn event(st: &mut Self, _: &ZwlrDataControlSourceV1, event: zwlr_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } if mime_type == "image/png" => {
                // Written from a thread: a slow reader doesn't hold up the
                // next paste.
                let png = st.png.clone();
                std::thread::spawn(move || {
                    let fd: OwnedFd = fd;
                    let mut f = std::fs::File::from(fd);
                    let _ = f.write_all(&png);
                });
            }
            zwlr_data_control_source_v1::Event::Cancelled => st.done = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::IntoRawFd;

    #[test]
    fn reads_the_compositors_picture() {
        // 2x2 RGBA with a stride of 12 (4 bytes of padding a row).
        let rows: Vec<u8> = vec![1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 0, 7, 8, 9, 255, 10, 11, 12, 255, 0, 0, 0, 0];
        let mut f = tempfile_with(&rows);
        let img = super::read_picture(f.take().unwrap(), 2, 2, 12).unwrap();
        assert_eq!(img.get_pixel(1, 1).0, [10, 11, 12, 255]);
        assert_eq!(img.get_pixel(0, 1).0, [7, 8, 9, 255]);
        let f2 = tempfile_with(&rows[..10]);
        assert!(super::read_picture(f2.unwrap(), 2, 2, 12).is_err());
    }

    fn tempfile_with(b: &[u8]) -> Option<i32> {
        let fd = unsafe { libc::memfd_create(c"t".as_ptr(), 0) };
        let mut f = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
        f.write_all(b).unwrap();
        // The offset left at the end, as a writer leaves it: the reader
        // must start from the beginning by itself.
        Some(f.into_raw_fd())
    }

    #[test]
    fn args() {
        let a: Vec<String> = ["save", "--kind", "snip", "--width", "10"].iter().map(|s| s.to_string()).collect();
        assert_eq!(super::arg(&a, "--kind").as_deref(), Some("snip"));
        assert_eq!(super::arg(&a, "--height"), None);
    }
}
