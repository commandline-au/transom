//! X11 windows' own icons (`_NET_WM_ICON`: Wine sets it from a Windows
//! program's WM_SETICON, Avalonia from a window's Icon), shown in the title
//! bars the compositor draws. A Quill script's window with icon='x.ico'
//! showed none (the Dell M4700). Read over a connection of our own to
//! XWayland, once per window and again when the window says it changed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use crate::state::{AnvilState, Backend};
use smithay::reexports::calloop::{LoopHandle, channel};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
use x11rb::rust_connection::RustConnection;

/// An icon as RGBA pixels (not premultiplied).
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

static DISPLAY: AtomicU32 = AtomicU32::new(u32::MAX);
/// A window's entry: being read, or read (with or without an icon).
enum Entry {
    Pending,
    Done(Option<Arc<Icon>>),
}
type Cache = HashMap<u32, Entry>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
/// The reader: one thread with its own connection, so a busy or stuck
/// XWayland never holds up drawing (reading in the drawing code froze the
/// whole desktop while it waited).
static ASK: Mutex<Option<mpsc::Sender<(u32, u32)>>> = Mutex::new(None);

/// Told when an icon has been read, to draw it (the title bars are redrawn
/// with every frame).
static READY: Mutex<Option<channel::Sender<()>>> = Mutex::new(None);

/// XWayland's display, once it is ready.
pub fn set_display<B: Backend + 'static>(handle: &LoopHandle<'static, AnvilState<B>>, display: u32) {
    DISPLAY.store(display, Ordering::Relaxed);
    let (tx, rx) = channel::channel::<()>();
    if handle
        .insert_source(rx, |_, _, state| {
            state.needs_redraw = true;
        })
        .is_ok()
    {
        if let Ok(mut r) = READY.lock() {
            *r = Some(tx);
        }
    }
}

/// A window's icon, nearest the size wanted (pixels), if it has been read;
/// otherwise it is asked for, and a later call has it.
pub fn get(window: u32, want: u32) -> Option<Arc<Icon>> {
    let mut cache = CACHE.lock().ok()?;
    let cache = cache.get_or_insert_with(HashMap::new);
    match cache.get(&window) {
        Some(Entry::Done(i)) => return i.clone(),
        Some(Entry::Pending) => return None,
        None => {}
    }
    if cache.len() > 512 {
        cache.retain(|_, e| matches!(e, Entry::Pending));
    }
    cache.insert(window, Entry::Pending);
    let mut ask = ASK.lock().ok()?;
    let tx = ask.get_or_insert_with(|| {
        let (tx, rx) = mpsc::channel::<(u32, u32)>();
        let _ = std::thread::Builder::new().name("x11-icons".into()).spawn(move || reader(rx));
        tx
    });
    if tx.send((window, want)).is_err() {
        *ask = None;
    }
    None
}

/// Reads again a window that had no icon when last read (programs often
/// set theirs just after the window opens).
pub fn retry(window: u32) {
    if let Ok(mut c) = CACHE.lock() {
        if let Some(c) = c.as_mut() {
            if matches!(c.get(&window), Some(Entry::Done(None))) {
                c.remove(&window);
            }
        }
    }
}

/// Forgets a window's icon (it changed, or the window went).
pub fn forget(window: u32) {
    if let Ok(mut c) = CACHE.lock() {
        if let Some(c) = c.as_mut() {
            c.remove(&window);
        }
    }
}

fn reader(rx: mpsc::Receiver<(u32, u32)>) {
    let mut conn: Option<(RustConnection, u32)> = None;
    while let Ok((window, want)) = rx.recv() {
        let icon = fetch(&mut conn, window, want).map(Arc::new);
        if let Ok(mut c) = CACHE.lock() {
            let c = c.get_or_insert_with(HashMap::new);
            // Only if still wanted (not forgotten meanwhile).
            if matches!(c.get(&window), Some(Entry::Pending)) {
                let has = icon.is_some();
                c.insert(window, Entry::Done(icon));
                if has {
                    if let Some(tx) = READY.lock().ok().and_then(|r| r.clone()) {
                        let _ = tx.send(());
                    }
                }
            }
        }
    }
}

fn fetch(conn: &mut Option<(RustConnection, u32)>, window: u32, want: u32) -> Option<Icon> {
    let display = DISPLAY.load(Ordering::Relaxed);
    if display == u32::MAX {
        return None;
    }
    if conn.is_none() {
        let (c, _) = x11rb::connect(Some(&format!(":{display}"))).ok()?;
        let atom = c.intern_atom(false, b"_NET_WM_ICON").ok()?.reply().ok()?.atom;
        *conn = Some((c, atom));
    }
    let (c, atom) = conn.as_ref()?;
    let reply = match c.get_property(false, window, *atom, AtomEnum::CARDINAL, 0, 1 << 20).map(|r| r.reply()) {
        Ok(Ok(r)) => r,
        Ok(Err(x11rb::errors::ReplyError::X11Error(_))) => return None,
        _ => {
            // The connection broke (XWayland restarted): a new one next time.
            *conn = None;
            return None;
        }
    };
    let data: Vec<u32> = reply.value32()?.collect();
    pick(&data, want).map(|i| shrink(i, want))
}

/// An icon no bigger than needed (a 256-pixel icon is drawn at 16): kept
/// small in the cache.
fn shrink(i: Icon, want: u32) -> Icon {
    let want = want.max(1);
    if i.width <= want * 2 && i.height <= want * 2 {
        return i;
    }
    let scale = (i.width.max(i.height) as f32) / (want as f32);
    let (w, h) = (((i.width as f32 / scale).round() as u32).max(1), ((i.height as f32 / scale).round() as u32).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            // The average of the pixels each new one covers.
            let (x0, x1) = ((x * i.width / w), (((x + 1) * i.width / w).max(x * i.width / w + 1)));
            let (y0, y1) = ((y * i.height / h), (((y + 1) * i.height / h).max(y * i.height / h + 1)));
            let mut sum = [0u32; 4];
            let mut n = 0;
            for sy in y0..y1.min(i.height) {
                for sx in x0..x1.min(i.width) {
                    let o = ((sy * i.width + sx) * 4) as usize;
                    for k in 0..4 {
                        sum[k] += i.rgba[o + k] as u32;
                    }
                    n += 1;
                }
            }
            let n = n.max(1);
            rgba.extend(sum.iter().map(|v| (v / n) as u8));
        }
    }
    Icon { width: w, height: h, rgba }
}

/// The icon nearest `want` pixels square (the smallest at least that big,
/// else the largest) from _NET_WM_ICON's list of width, height, ARGB pixels.
fn pick(data: &[u32], want: u32) -> Option<Icon> {
    let mut i = 0;
    let mut best: Option<(u32, u32, usize)> = None;
    while i + 2 <= data.len() {
        let (w, h) = (data[i], data[i + 1]);
        let n = (w as usize).checked_mul(h as usize)?;
        if w == 0 || h == 0 || i + 2 + n > data.len() {
            break;
        }
        let better = match best {
            None => true,
            Some((bw, _, _)) => (w >= want && (bw < want || w < bw)) || (bw < want && w > bw),
        };
        if better {
            best = Some((w, h, i + 2));
        }
        i += 2 + n;
    }
    let (w, h, at) = best?;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for &p in &data[at..at + (w * h) as usize] {
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
    }
    Some(Icon { width: w, height: h, rgba })
}

#[cfg(test)]
mod tests {
    #[test]
    fn nearest_size() {
        // A 2x2 and a 4x4 icon; 3 wanted: the 4x4 (the smallest at least as big).
        let mut d = vec![2, 2];
        d.extend([0xff0000ffu32; 4]);
        d.extend([4, 4]);
        d.extend([0x80ff0000u32; 16]);
        let i = super::pick(&d, 3).unwrap();
        assert_eq!((i.width, i.height), (4, 4));
        assert_eq!(&i.rgba[..4], &[0xff, 0, 0, 0x80]);
        let small = super::pick(&d, 1).unwrap();
        assert_eq!((small.width, small.height), (2, 2));
        assert!(super::pick(&[5, 5, 1], 16).is_none());
    }

    #[test]
    fn shrinks_big_icons() {
        let big = super::Icon { width: 256, height: 256, rgba: vec![200; 256 * 256 * 4] };
        let s = super::shrink(big, 32);
        assert_eq!((s.width, s.height), (32, 32));
        assert_eq!(s.rgba.len(), 32 * 32 * 4);
        assert_eq!(s.rgba[0], 200);
    }
}
