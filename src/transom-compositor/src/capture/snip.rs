//! Screenshots (docs/screen-sharing.md, "The screenshot tool").
//!
//! - **Print Screen**: every screen, as one picture, to the clipboard and
//!   Pictures\Screenshots.
//! - **Windows+Shift+S**: the screens freeze (each read back once into
//!   memory), dim, and a bar offers a rectangle, a window or a whole
//!   screen, as Windows' Snipping Tool does; also the pointer (off by
//!   default) and a wait of 3 or 5 seconds with the screen live, to catch
//!   an open menu or a tooltip, with a countdown that is never in the
//!   picture.
//! - **The Screenshot portal** (an app asking) shows the same view with
//!   the app's name on the bar; the chosen picture becomes a one-shot
//!   source for the portal, or one pixel's colour for PickColor.
//!
//! The compositor only takes the picture: saving it, the clipboard, the
//! notification and the markup window are transom-screenshot's (in
//! transom-desktop), started with the pixels in a sealed memory file on its
//! descriptor 3, so no picture passes through a file on disc or another
//! program.
//!
//! Frozen pictures live only while the snip view shows (a few MB per
//! screen) and go with it.

use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use slint::platform::WindowEvent;
use slint::{ModelRc, VecModel};
use smithay::desktop::space::SpaceElement;
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    output::Output,
    reexports::{calloop::timer::{TimeoutAction, Timer}, wayland_server::{backend::ClientId, Resource}},
    utils::{Logical, Point, Transform, SERIAL_COUNTER},
};
use transom_protocols::server::capture::transom_capture_pick_v1::TransomCapturePickV1;

use super::geometry::{self, Picture, Placed, Rect};
use super::{Target, KIND_REGION, KIND_SCREEN, KIND_WINDOW, PURPOSE_PICK_COLOR};
use crate::state::{AnvilState, Backend};
use crate::ui::{self, SnipBox, SnipCountdown, SnipScreen};

/// The screenshot settings the snip bar changes (kept in
/// ~/Settings/screenshot.ini, beside the person's other settings).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Draw the pointer into pictures (off by default, as on Windows).
    pub pointer: bool,
    /// The taskbar (the desktop's own layers: taskbar, its menus,
    /// notifications) in pictures: on by default, the screen as it looks.
    pub taskbar: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { pointer: false, taskbar: true }
    }
}

impl Settings {
    fn path() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(std::path::Path::new(&home).join("Settings").join("screenshot.ini"))
    }

    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "pointer" {
                    s.pointer = matches!(v.trim(), "yes" | "true" | "on" | "1");
                }
                if k.trim() == "taskbar" {
                    s.taskbar = !matches!(v.trim(), "no" | "false" | "off" | "0");
                }
            }
        }
        s
    }

    pub fn load() -> Settings {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&p, format!("[screenshot]\npointer = {}\ntaskbar = {}\n", if self.pointer { "yes" } else { "no" }, if self.taskbar { "yes" } else { "no" })) {
            tracing::warn!("writing {}: {e}", p.display());
        }
    }
}

/// Who a snip is for.
#[derive(Debug, Clone)]
pub enum SnipFor {
    /// The person (Print Screen or Windows+Shift+S): to transom-screenshot.
    Own,
    /// An app through the Screenshot portal.
    Portal { pick: TransomCapturePickV1, client: ClientId, app: String, kinds: u32, color: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FreezeThen {
    /// Print Screen: save every screen at once.
    SaveAll,
    /// Show the snip view.
    Snip,
}

/// The pointer's picture where it was when the screens froze.
#[derive(Debug, Clone)]
pub struct CursorPicture {
    pub picture: Picture,
    /// Its top-left corner on the desktop, in logical pixels, and its
    /// pixels per logical pixel.
    pub at: Point<f64, Logical>,
    pub scale: f64,
}

/// Screens being read back for a screenshot (render.rs fills it).
#[derive(Debug)]
pub struct Freeze {
    pub then: FreezeThen,
    pub who: SnipFor,
    wanted: Vec<(Output, Rect)>,
    got: Vec<(Output, Rect, Picture)>,
    pub failed: bool,
    pub cursor: Option<CursorPicture>,
    pub pointer_at: Point<f64, Logical>,
}

impl Freeze {
    pub fn wants(&self, o: &Output) -> bool {
        self.wanted.iter().any(|(w, _)| w == o) && !self.got.iter().any(|(g, _, _)| g == o)
    }

    pub fn add(&mut self, o: &Output, p: Picture) {
        if let Some((_, r)) = self.wanted.iter().find(|(w, _)| w == o) {
            self.got.push((o.clone(), *r, p));
        }
    }

    pub fn complete(&self) -> bool {
        self.got.len() == self.wanted.len()
    }

    /// The pointer's picture, from the cursor theme's ARGB8888 image (the
    /// one drawn now), placed with its hotspot at the pointer.
    pub fn set_cursor(&mut self, argb: &[u8], w: u32, h: u32, xhot: u32, yhot: u32, scale: u32) {
        let Some(mut p) = Picture::from_rows(w, h, w * 4, argb) else { return };
        for px in p.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let s = scale.max(1) as f64;
        let at = Point::from((self.pointer_at.x - xhot as f64 / s, self.pointer_at.y - yhot as f64 / s));
        self.cursor = Some(CursorPicture { picture: p, at, scale: s });
    }
}

/// The snip view, while it shows.
pub struct Snip {
    pub ui: ui::Ui<SnipScreen>,
    pub who: SnipFor,
    /// Each screen's frozen picture, where it is, and the buffer drawn.
    pub frames: Vec<(Output, Rect, Picture, MemoryRenderBuffer)>,
    pub cursor: Option<CursorPicture>,
    /// The desktop's top-left corner (the view's 0, 0).
    pub origin: Point<i32, Logical>,
}

impl std::fmt::Debug for Snip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snip").field("frames", &self.frames.len()).finish()
    }
}

/// A delayed snip counting down.
pub struct Countdown {
    pub ui: ui::Ui<SnipCountdown>,
    pub who: SnipFor,
    pub until: Instant,
}

impl std::fmt::Debug for Countdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Countdown").finish()
    }
}

/// What the snip view's buttons did (Slint callbacks run inside dispatch).
#[derive(Debug, Clone, Copy)]
enum SnipAction {
    Chosen(f32, f32, f32, f32),
    Picked(f32, f32),
    Cancel,
    Wait(i32),
    Pointer(bool),
    Taskbar(bool),
    Tips(bool),
    WalkThroughDone,
}

thread_local! {
    static ACTION: std::cell::Cell<Option<SnipAction>> = const { std::cell::Cell::new(None) };
}

/// The pointer drawn into a picture of the desktop (`scale` pixels per
/// logical pixel, `origin` its top-left corner on the desktop).
pub fn draw_pointer(p: &mut Picture, cursor: &CursorPicture, origin: Point<i32, Logical>, scale: f64) {
    let k = scale / cursor.scale;
    let x0 = ((cursor.at.x - origin.x as f64) * scale).round() as i32;
    let y0 = ((cursor.at.y - origin.y as f64) * scale).round() as i32;
    let (cw, ch) = ((cursor.picture.width as f64 * k).round() as i32, (cursor.picture.height as f64 * k).round() as i32);
    for y in 0..ch {
        for x in 0..cw {
            let (dx, dy) = (x0 + x, y0 + y);
            if dx < 0 || dy < 0 || dx >= p.width as i32 || dy >= p.height as i32 {
                continue;
            }
            let sx = ((x as f64 / k) as u32).min(cursor.picture.width - 1);
            let sy = ((y as f64 / k) as u32).min(cursor.picture.height - 1);
            let si = (sy * cursor.picture.stride + sx * 4) as usize;
            let s = &cursor.picture.pixels[si..si + 4];
            let a = s[3] as u32;
            if a == 0 {
                continue;
            }
            let di = (dy as u32 * p.stride + dx as u32 * 4) as usize;
            // The theme's pixels are premultiplied.
            for c in 0..3 {
                p.pixels[di + c] = (s[c] as u32 + p.pixels[di + c] as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
}

/// A sealed in-memory file holding a picture's pixels, for transom-screenshot.
fn memfd_with(p: &Picture) -> Option<OwnedFd> {
    let fd = unsafe { libc::memfd_create(c"transom-screenshot".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    if fd < 0 {
        return None;
    }
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    f.write_all(&p.pixels).ok()?;
    // Back to the start: the program gets this open file (its offset with
    // it), and reads from where the writing left off.
    use std::io::Seek;
    f.seek(std::io::SeekFrom::Start(0)).ok()?;
    unsafe { libc::fcntl(f.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL) };
    Some(OwnedFd::from(f))
}

impl<B: Backend + 'static> AnvilState<B> {
    fn capture_busy(&self) -> bool {
        self.capture.freeze.is_some() || self.capture.snip.is_some() || self.capture.picker.is_some() || self.capture.countdown.is_some() || self.capture_blacked_out() || self.power.screens_off
    }

    /// Starts reading every screen back (Print Screen, Windows+Shift+S, or
    /// the portal). False if it can't now.
    pub fn start_freeze(&mut self, then: FreezeThen, who: SnipFor) -> bool {
        if self.remote || self.capture_busy() {
            return false;
        }
        let wanted: Vec<(Output, Rect)> = self.space.outputs().filter_map(|o| self.space.output_geometry(o).map(|g| (o.clone(), Rect::new(g.loc.x, g.loc.y, g.size.w, g.size.h)))).collect();
        if wanted.is_empty() {
            return false;
        }
        self.capture.settings = Settings::load();
        let pointer_at = self.pointer.current_location();
        self.capture.freeze = Some(Freeze { then, who, wanted, got: Vec::new(), failed: false, cursor: None, pointer_at });
        // Every screen is repainted, and read back after it (render.rs).
        self.redraw();
        true
    }

    /// Print Screen.
    pub fn print_screen(&mut self) {
        if !self.start_freeze(FreezeThen::SaveAll, SnipFor::Own) {
            tracing::info!("Print Screen: not now (a screenshot is being taken, or the screen is locked)");
        }
    }

    /// Windows+Shift+S.
    pub fn snip_key(&mut self) {
        if !self.start_freeze(FreezeThen::Snip, SnipFor::Own) {
            tracing::info!("snip: not now");
        }
    }

    /// After a repaint: a screenshot whose screens are all read back goes on.
    pub fn capture_after_repaint(&mut self) {
        let Some(f) = self.capture.freeze.as_ref() else { return };
        if f.failed {
            let f = self.capture.freeze.take().unwrap();
            if let SnipFor::Portal { pick, .. } = f.who {
                pick.cancelled();
            }
            return;
        }
        if !f.complete() {
            return;
        }
        let f = self.capture.freeze.take().unwrap();
        match f.then {
            FreezeThen::SaveAll => {
                let placed: Vec<Placed<'_>> = f.got.iter().map(|(_, r, p)| Placed { geometry: *r, picture: p }).collect();
                let origin: Point<i32, Logical> = (f.got.iter().map(|g| g.1.x).min().unwrap_or(0), f.got.iter().map(|g| g.1.y).min().unwrap_or(0)).into();
                if let Some((mut p, scale)) = geometry::join(&placed) {
                    if self.capture.settings.pointer {
                        if let Some(c) = &f.cursor {
                            draw_pointer(&mut p, c, origin, scale);
                        }
                    }
                    self.send_to_screenshot_tool(&p, "screen");
                }
            }
            FreezeThen::Snip => self.open_snip(f),
        }
    }

    fn open_snip(&mut self, f: Freeze) {
        let Some(u) = ui::Ui::new(SnipScreen::new).map(ui::Ui::accessible) else {
            if let SnipFor::Portal { pick, .. } = f.who {
                pick.cancelled();
            }
            return;
        };
        let x0 = f.got.iter().map(|g| g.1.x).min().unwrap_or(0);
        let y0 = f.got.iter().map(|g| g.1.y).min().unwrap_or(0);
        let x1 = f.got.iter().map(|g| g.1.x + g.1.w).max().unwrap_or(1);
        let y1 = f.got.iter().map(|g| g.1.y + g.1.h).max().unwrap_or(1);
        u.set_size((x1 - x0) as u32, (y1 - y0) as u32);
        let c = &u.component;
        let bx = |r: Rect| SnipBox { x: (r.x - x0) as f32, y: (r.y - y0) as f32, w: r.w as f32, h: r.h as f32 };
        c.set_screens(ModelRc::new(VecModel::from(f.got.iter().map(|g| bx(g.1)).collect::<Vec<_>>())));
        // Windows bottom to top (the top one gets the click).
        let wins: Vec<SnipBox> = self
            .space
            .elements()
            .filter(|w| self.window_order.contains(w) && !w.is_minimized())
            .filter_map(|w| {
                let loc = self.space.element_location(w)?;
                let g = w.geometry();
                Some(bx(Rect::new(g.loc.x + loc.x, g.loc.y + loc.y, g.size.w, g.size.h)))
            })
            .collect();
        c.set_windows(ModelRc::new(VecModel::from(wins)));
        let first = f.got.first().map(|g| g.1).unwrap_or_default();
        c.set_bar_x((first.x - x0 + first.w / 2) as f32);
        c.set_pointer(self.capture.settings.pointer);
        c.set_taskbar(self.capture.settings.taskbar);
        c.set_tips(transom_config::tips::on());
        c.set_walk_through(matches!(f.who, SnipFor::Own) && transom_config::tips::should_show("snip"));
        match &f.who {
            SnipFor::Own => c.set_heading("".into()),
            SnipFor::Portal { app, kinds, color, .. } => {
                let who = if app.is_empty() { "An app".to_string() } else { app.clone() };
                c.set_heading(if *color { format!("{who} asks for the colour of a point on the screen").into() } else { format!("{who} asks for a screenshot: choose what to give it").into() });
                c.set_color_mode(*color);
                c.set_allow_rectangle(kinds & KIND_REGION != 0);
                c.set_allow_window(kinds & KIND_WINDOW != 0);
                c.set_allow_screen(kinds & KIND_SCREEN != 0);
                c.set_mode(if kinds & KIND_REGION != 0 { 0 } else if kinds & KIND_WINDOW != 0 { 1 } else { 2 });
            }
        }
        c.on_chosen(|x, y, w, h| ACTION.with(|a| a.set(Some(SnipAction::Chosen(x, y, w, h)))));
        c.on_picked(|x, y| ACTION.with(|a| a.set(Some(SnipAction::Picked(x, y)))));
        c.on_cancel(|| ACTION.with(|a| a.set(Some(SnipAction::Cancel))));
        c.on_wait(|n| ACTION.with(|a| a.set(Some(SnipAction::Wait(n)))));
        c.on_pointer_changed(|on| ACTION.with(|a| a.set(Some(SnipAction::Pointer(on)))));
        c.on_taskbar_changed(|on| ACTION.with(|a| a.set(Some(SnipAction::Taskbar(on)))));
        c.on_tips_changed(|on| ACTION.with(|a| a.set(Some(SnipAction::Tips(on)))));
        c.on_walk_through_done(|| ACTION.with(|a| a.set(Some(SnipAction::WalkThroughDone))));
        c.invoke_take_keys();
        let frames = f
            .got
            .into_iter()
            .map(|(o, r, p)| {
                let buf = MemoryRenderBuffer::from_slice(&p.pixels, Fourcc::Abgr8888, (p.width as i32, p.height as i32), 1, Transform::Normal, None);
                (o, r, p, buf)
            })
            .collect();
        self.capture.snip = Some(Snip { ui: u, who: f.who, frames, cursor: f.cursor, origin: (x0, y0).into() });
        // The program under the pointer keeps the keyboard (R13): the snip
        // view takes its input before any program sees it, so a menu or a
        // dialog that closes when its program loses focus (Starsworn's
        // report dialog) stays open for a delayed snip. (Until R13 the
        // keyboard went to nothing here.)
        self.arm_capture_view();
        self.redraw_again_soon();
    }

    /// Clicks and keys count half a second after the picker or snip view
    /// opens (a click meant for something else doesn't choose).
    pub fn arm_capture_view(&mut self) {
        let _ = self.handle.insert_source(Timer::from_duration(Duration::from_millis(500)), |_, _, data| {
            if let Some(s) = &data.capture.snip {
                s.ui.component.set_armed(true);
            }
            if let Some(p) = &data.capture.picker {
                p.ui.component.set_armed(true);
            }
            data.redraw();
            TimeoutAction::Drop
        });
    }

    pub fn snip_event(&mut self, ev: WindowEvent) {
        if let Some(s) = &self.capture.snip {
            s.ui.dispatch(ev);
        }
        let Some(a) = ACTION.with(|a| a.take()) else { return };
        match a {
            SnipAction::Pointer(on) => {
                self.capture.settings.pointer = on;
                self.capture.settings.save();
            }
            SnipAction::Taskbar(on) => {
                self.capture.settings.taskbar = on;
                self.capture.settings.save();
                // Taken again with or without the taskbar, the view reopening.
                if let Some(s) = self.capture.snip.take() {
                    if !self.start_freeze(FreezeThen::Snip, s.who.clone()) {
                        self.capture.snip = Some(s);
                    }
                }
            }
            SnipAction::Tips(on) => transom_config::tips::set_on(on),
            SnipAction::WalkThroughDone => {
                transom_config::tips::dismiss("snip");
                if let Some(s) = &self.capture.snip {
                    s.ui.component.set_walk_through(false);
                }
            }
            SnipAction::Cancel => self.close_snip(None),
            SnipAction::Wait(n) => {
                let Some(s) = self.capture.snip.take() else { return };
                self.start_countdown(s.who, n.clamp(1, 10) as u64);
                self.redraw();
            }
            SnipAction::Chosen(x, y, w, h) => self.close_snip(Some(Rect::new(x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32))),
            SnipAction::Picked(x, y) => self.snip_color(x as i32, y as i32),
        }
        self.redraw();
    }

    /// Closes the snip view with the chosen rectangle (view coordinates)
    /// or none (cancelled).
    fn close_snip(&mut self, chosen: Option<Rect>) {
        let Some(s) = self.capture.snip.take() else { return };
        let picture = chosen.and_then(|r| {
            let placed: Vec<Placed<'_>> = s.frames.iter().map(|(_, g, p, _)| Placed { geometry: *g, picture: p }).collect();
            let (mut whole, scale) = geometry::join(&placed)?;
            if self.capture.settings.pointer && matches!(s.who, SnipFor::Own) {
                if let Some(c) = &s.cursor {
                    draw_pointer(&mut whole, c, s.origin, scale);
                }
            }
            let p = whole.crop(r.scale_out(scale))?;
            Some((p, r))
        });
        match (&s.who, picture) {
            (SnipFor::Own, Some((p, _))) => self.send_to_screenshot_tool(&p, "snip"),
            (SnipFor::Own, None) => {}
            (SnipFor::Portal { pick, client, app, .. }, Some((p, r))) => {
                let token = self.capture.grant(client.clone(), super::PURPOSE_SCREENSHOT, Target::Picture(std::sync::Arc::new(p)), app, "Screenshot");
                pick.source(token, KIND_REGION, "Screenshot".into(), r.x + s.origin.x, r.y + s.origin.y, r.w, r.h);
                pick.done();
            }
            (SnipFor::Portal { pick, .. }, None) => pick.cancelled(),
        }
        drop(s);
        self.next_pick();
    }

    fn snip_color(&mut self, x: i32, y: i32) {
        let Some(s) = self.capture.snip.take() else { return };
        let (dx, dy) = (x + s.origin.x, y + s.origin.y);
        let px = s.frames.iter().find(|(_, g, _, _)| g.contains(dx, dy)).and_then(|(_, g, p, _)| {
            let k = p.width as f64 / g.w.max(1) as f64;
            p.pixel(((dx - g.x) as f64 * k) as u32, ((dy - g.y) as f64 * k) as u32)
        });
        if let SnipFor::Portal { pick, .. } = &s.who {
            match px {
                Some((r, g, b)) => {
                    pick.color(r as u32 * 257, g as u32 * 257, b as u32 * 257);
                    pick.done();
                }
                None => pick.cancelled(),
            }
        }
        self.next_pick();
    }

    /// Waits `secs` with the screen live, showing the countdown, then
    /// freezes again and shows the snip view.
    fn start_countdown(&mut self, who: SnipFor, secs: u64) {
        let Some(u) = ui::Ui::new(SnipCountdown::new) else { return };
        u.set_size(340, 96);
        u.component.set_seconds(secs as i32);
        self.capture.countdown = Some(Countdown { ui: u, who, until: Instant::now() + Duration::from_secs(secs) });
        let _ = self.handle.insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, data| {
            data.redraw();
            let Some(c) = &data.capture.countdown else { return TimeoutAction::Drop };
            let left = c.until.saturating_duration_since(Instant::now());
            if left > Duration::from_millis(100) {
                c.ui.component.set_seconds(left.as_secs_f64().ceil() as i32);
                return TimeoutAction::ToDuration(Duration::from_secs(1).min(left));
            }
            let c = data.capture.countdown.take().unwrap();
            let who = c.who;
            drop(c.ui);
            // The countdown is gone before the screens are read back (and
            // was never drawn into captures anyway).
            if !data.start_freeze(FreezeThen::Snip, who.clone()) {
                if let SnipFor::Portal { pick, .. } = who {
                    pick.cancelled();
                }
            }
            TimeoutAction::Drop
        });
        self.redraw();
    }

    /// Hands a picture to transom-screenshot (saved, on the clipboard, a
    /// notification that opens the markup window).
    pub fn send_to_screenshot_tool(&mut self, p: &Picture, kind: &str) {
        let Some(fd) = memfd_with(p) else {
            tracing::warn!("screenshot: no memory file for the picture");
            return;
        };
        let args = ["save", "--kind", kind, "--width", &p.width.to_string(), "--height", &p.height.to_string(), "--stride", &p.stride.to_string(), "--fd", "3"];
        self.launch_with_fd("transom-screenshot", &args, fd);
    }

    /// A pick (or its client) went away: its picker or snip view closes.
    pub fn forget_pick(&mut self, res: &TransomCapturePickV1) {
        self.capture.picks.retain(|p| &p.resource != res);
        if self.capture.picker.as_ref().is_some_and(|p| &p.pending.resource == res) {
            self.capture.picker = None;
            self.focus_top(SERIAL_COUNTER.next_serial());
            self.redraw();
        }
        let ours = |w: &SnipFor| matches!(w, SnipFor::Portal { pick, .. } if pick == res);
        if self.capture.snip.as_ref().is_some_and(|s| ours(&s.who)) {
            self.capture.snip = None;
            self.focus_top(SERIAL_COUNTER.next_serial());
            self.redraw();
        }
        if self.capture.freeze.as_ref().is_some_and(|f| ours(&f.who)) {
            self.capture.freeze = None;
        }
        if self.capture.countdown.as_ref().is_some_and(|c| ours(&c.who)) {
            self.capture.countdown = None;
        }
        self.next_pick();
    }

    /// The lock screen or secure prompt came up: the picker and the snip
    /// view give way (their questions are cancelled, never left under it).
    pub fn capture_views_give_way(&mut self) {
        if !self.capture_blacked_out() {
            return;
        }
        if let Some(p) = self.capture.picker.take() {
            p.pending.resource.cancelled();
        }
        if let Some(s) = self.capture.snip.take() {
            if let SnipFor::Portal { pick, .. } = s.who {
                pick.cancelled();
            }
        }
        if let Some(c) = self.capture.countdown.take() {
            if let SnipFor::Portal { pick, .. } = c.who {
                pick.cancelled();
            }
        }
        if let Some(f) = self.capture.freeze.take() {
            if let SnipFor::Portal { pick, .. } = f.who {
                pick.cancelled();
            }
        }
    }

    /// A portal's screenshot or colour question: the snip view.
    pub fn start_portal_snip(&mut self, pick: TransomCapturePickV1, client: ClientId, app: String, purpose: u32, kinds: u32) {
        let color = purpose == PURPOSE_PICK_COLOR;
        let kinds = if color { KIND_REGION } else if kinds & (KIND_REGION | KIND_WINDOW | KIND_SCREEN) == 0 { KIND_REGION | KIND_WINDOW | KIND_SCREEN } else { kinds };
        let who = SnipFor::Portal { pick: pick.clone(), client, app, kinds, color };
        if !pick.is_alive() || !self.start_freeze(FreezeThen::Snip, who) {
            pick.cancelled();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        assert_eq!(Settings::parse(""), Settings { pointer: false, taskbar: true });
        assert_eq!(Settings::parse("[screenshot]\npointer = yes\n"), Settings { pointer: true, taskbar: true });
        assert_eq!(Settings::parse("pointer=no"), Settings { pointer: false, taskbar: true });
    }

    #[test]
    fn pointer_goes_where_it_was() {
        let mut p = Picture::new(20, 20);
        // A 2x2 white cursor (premultiplied, opaque) at (5, 6) on a desktop
        // starting at (0, 0), drawn at 200%.
        let mut c = Picture::new(2, 2);
        c.pixels.fill(255);
        let cur = CursorPicture { picture: c, at: (5.0, 6.0).into(), scale: 1.0 };
        draw_pointer(&mut p, &cur, (0, 0).into(), 2.0);
        assert_eq!(p.pixel(10, 12), Some((255, 255, 255)));
        assert_eq!(p.pixel(13, 15), Some((255, 255, 255)));
        assert_eq!(p.pixel(14, 16), Some((0, 0, 0)));
        assert_eq!(p.pixel(9, 12), Some((0, 0, 0)));
    }

    #[test]
    fn memory_file_holds_the_pixels() {
        let mut p = Picture::new(3, 2);
        p.pixels.iter_mut().enumerate().for_each(|(i, b)| *b = i as u8);
        let fd = memfd_with(&p).expect("memfd");
        let mut f = std::fs::File::from(fd);
        use std::io::Read;
        // Read as handed over, from where it stands (the start).
        let mut back = Vec::new();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back, p.pixels);
        // sealed: it can't be written any more
        assert!(f.write_all(b"x").is_err());
    }
}
