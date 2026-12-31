//! The remote desktop's compositor (roadmap step 12; docs/remote.md): no
//! screen and no input devices of its own. It draws in software (Pixman)
//! into a frame in memory, at the size asked for, and takes input from the
//! remote desktop server. Both go through $XDG_RUNTIME_DIR/transom-remote:
//!
//! - `frame`: the picture, width x height pixels of 4 bytes (B, G, R, x),
//!   rows one after another;
//! - `control.sock`: one client at a time (the server). On connecting it
//!   gets `size W H`; after each frame drawn, `frame X Y W H` for each
//!   changed rectangle, then `done`; it answers `ack` once it has read
//!   them (until then no new frame is drawn into the picture). It sends
//!   input as lines: `key CODE 1|0` (Linux key codes), `move X Y`,
//!   `button CODE 1|0` (BTN_LEFT is 272), `wheel V H` (clicks). `size W H`
//!   changes the desktop's size (someone connected again from a window of
//!   another size): `frame` is made anew and `size W H` comes back, so the
//!   server maps the new one.
//!
//! With --greeter it is the sign-in screen (screens.rs) for a connection
//! that brought no password: no programs and no shell, and it ends once
//! someone has signed in or nobody is connected any more.

use crate::{
    drawing::PointerElement,
    render::CustomRenderElements,
    state::{take_presentation_feedback, AnvilState, Backend},
};
use smithay::{
    backend::{
        allocator::Fourcc,
        input::{
            AbsolutePositionEvent, Axis, AxisRelativeDirection, AxisSource, ButtonState, Device, DeviceCapability, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
            PointerAxisEvent, PointerButtonEvent, PointerMotionAbsoluteEvent, UnusedEvent,
        },
        renderer::{
            damage::OutputDamageTracker,
            element::{memory::MemoryRenderBuffer, AsRenderElements},
            pixman::PixmanRenderer,
            Bind,
        },
    },
    input::{
        keyboard::{Keycode, LedState},
        pointer::CursorImageStatus,
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, Mode as LoopMode, PostAction},
        pixman,
        wayland_server::{protocol::wl_surface::WlSurface, Display},
    },
    utils::{Scale, Transform},
};
use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tracing::{error, info, warn};

const OUTPUT: &str = "REMOTE-1";

pub struct HeadlessData {
    renderer: PixmanRenderer,
    frame: pixman::Image<'static, 'static>,
    /// Where `frame`'s pixels are mapped, and how many bytes.
    mapped: (*mut u32, usize),
    damage: OutputDamageTracker,
    width: i32,
    height: i32,
    /// The first frame is drawn whole; then only what changed.
    drawn: bool,
    cursor: crate::cursor::Cursor,
    pointer_images: Vec<(xcursor::parser::Image, MemoryRenderBuffer)>,
    pointer_element: PointerElement,
    client: Option<UnixStream>,
    /// Which connection `client` is (an old one ending mustn't forget a new one).
    client_id: u64,
    /// What the client sent that isn't a whole line yet.
    partial: String,
    /// The client hasn't acknowledged the last frame yet.
    waiting: bool,
    /// Something changed while waiting: draw once the ack comes.
    pending: bool,
    started: Instant,
    /// When the last client left (the sign-in screen ends soon after).
    alone_since: Option<Instant>,
}

impl Backend for HeadlessData {
    fn seat_name(&self) -> String {
        "remote".into()
    }
    fn reset_buffers(&mut self, _output: &Output) {
        self.drawn = false;
    }
    fn early_import(&mut self, _surface: &WlSurface) {}
    fn update_led_state(&mut self, _led_state: LedState) {}
}

/// The remote input device (one, with a keyboard and a pointer).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteDevice;

impl Device for RemoteDevice {
    fn id(&self) -> String {
        "remote".into()
    }
    fn name(&self) -> String {
        "Remote desktop".into()
    }
    fn has_capability(&self, c: DeviceCapability) -> bool {
        matches!(c, DeviceCapability::Keyboard | DeviceCapability::Pointer)
    }
    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }
    fn syspath(&self) -> Option<PathBuf> {
        None
    }
}

#[derive(Debug)]
pub struct RemoteInput;

#[derive(Debug, Clone, Copy)]
pub struct RemoteKey {
    time: u64,
    code: u32,
    pressed: bool,
}
#[derive(Debug, Clone, Copy)]
pub struct RemoteButton {
    time: u64,
    code: u32,
    pressed: bool,
}
#[derive(Debug, Clone, Copy)]
pub struct RemoteAxis {
    time: u64,
    vertical: f64,
    horizontal: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct RemoteMove {
    time: u64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

macro_rules! remote_event {
    ($t:ty) => {
        impl Event<RemoteInput> for $t {
            fn time(&self) -> u64 {
                self.time
            }
            fn device(&self) -> RemoteDevice {
                RemoteDevice
            }
        }
    };
}
remote_event!(RemoteKey);
remote_event!(RemoteButton);
remote_event!(RemoteAxis);
remote_event!(RemoteMove);

impl KeyboardKeyEvent<RemoteInput> for RemoteKey {
    fn key_code(&self) -> Keycode {
        // XKB key codes are Linux's plus 8.
        Keycode::new(self.code + 8)
    }
    fn state(&self) -> KeyState {
        if self.pressed { KeyState::Pressed } else { KeyState::Released }
    }
    fn count(&self) -> u32 {
        u32::from(self.pressed)
    }
}

impl PointerButtonEvent<RemoteInput> for RemoteButton {
    fn button_code(&self) -> u32 {
        self.code
    }
    fn state(&self) -> ButtonState {
        if self.pressed { ButtonState::Pressed } else { ButtonState::Released }
    }
}

impl PointerAxisEvent<RemoteInput> for RemoteAxis {
    fn amount(&self, axis: Axis) -> Option<f64> {
        let v = if axis == Axis::Vertical { self.vertical } else { self.horizontal };
        (v != 0.0).then_some(v * 15.0)
    }
    fn amount_v120(&self, axis: Axis) -> Option<f64> {
        let v = if axis == Axis::Vertical { self.vertical } else { self.horizontal };
        (v != 0.0).then_some(v * 120.0)
    }
    fn source(&self) -> AxisSource {
        AxisSource::Wheel
    }
    fn relative_direction(&self, _axis: Axis) -> AxisRelativeDirection {
        AxisRelativeDirection::Identical
    }
}

impl PointerMotionAbsoluteEvent<RemoteInput> for RemoteMove {}

impl AbsolutePositionEvent<RemoteInput> for RemoteMove {
    fn x(&self) -> f64 {
        self.x
    }
    fn y(&self) -> f64 {
        self.y
    }
    fn x_transformed(&self, width: i32) -> f64 {
        self.x * f64::from(width) / self.width
    }
    fn y_transformed(&self, height: i32) -> f64 {
        self.y * f64::from(height) / self.height
    }
}

impl InputBackend for RemoteInput {
    type Device = RemoteDevice;
    type KeyboardKeyEvent = RemoteKey;
    type PointerAxisEvent = RemoteAxis;
    type PointerButtonEvent = RemoteButton;
    type PointerMotionEvent = UnusedEvent;
    type PointerMotionAbsoluteEvent = RemoteMove;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = UnusedEvent;
}

/// The folder the frame and control socket are in.
pub fn remote_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into())).join("transom-remote")
}

/// A shared, writable mapping of the frame file.
/// The picture's memory, in a new file: one the server may still have
/// mapped (at an earlier size) mustn't shrink under it.
fn map_frame(path: &std::path::Path, bytes: usize) -> std::io::Result<*mut u32> {
    use std::os::fd::AsRawFd;
    let _ = std::fs::remove_file(path);
    let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?;
    f.set_len(bytes as u64)?;
    let p = unsafe { libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) };
    if p == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    Ok(p as *mut u32)
}

/// The mapped picture as Pixman sees it.
fn frame_image(bits: *mut u32, width: i32, height: i32) -> pixman::Image<'static, 'static> {
    unsafe { pixman::Image::from_raw_mut(pixman::FormatCode::X8R8G8B8, width as usize, height as usize, bits, (width * 4) as usize, false) }.expect("a frame image")
}

/// How long the sign-in screen waits for a client before it ends.
const GREETER_ALONE: Duration = Duration::from_secs(10);

pub fn run_headless(width: i32, height: i32, greeter: bool) {
    let mut event_loop = EventLoop::try_new().unwrap();
    let display = Display::new().unwrap();
    let dir = remote_dir();
    let _ = std::fs::create_dir_all(&dir);
    let bytes = (width * height * 4) as usize;
    let bits = match map_frame(&dir.join("frame"), bytes) {
        Ok(b) => b,
        Err(e) => {
            warn!("the remote frame: {e}");
            return;
        }
    };
    let frame = frame_image(bits, width, height);
    let output = Output::new(
        OUTPUT.to_string(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Transom".into(), model: "Remote desktop".into() },
    );
    let mode = Mode { size: (width, height).into(), refresh: 60_000 };
    let data = HeadlessData {
        renderer: PixmanRenderer::new().expect("the software renderer"),
        frame,
        mapped: (bits, bytes),
        damage: OutputDamageTracker::from_output(&output),
        width,
        height,
        drawn: false,
        cursor: crate::cursor::Cursor::load(),
        pointer_images: Vec::new(),
        pointer_element: PointerElement::default(),
        client: None,
        client_id: 0,
        partial: String::new(),
        waiting: false,
        pending: true,
        started: Instant::now(),
        alone_since: Some(Instant::now()),
    };
    let mut state = AnvilState::init(display, event_loop.handle(), data, true);
    state.remote = true;
    state.greeter = greeter;
    // The title bars, the secure prompt, the window switcher and the lock
    // screen are drawn with it (without it none of them showed, and the
    // title bars were tried again in every frame).
    crate::ui::init();
    let _global = output.create_global::<AnvilState<HeadlessData>>(&state.display_handle);
    output.change_current_state(Some(mode), Some(Transform::Normal), None, Some((0, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    state.backend_data.damage = OutputDamageTracker::from_output(&output);
    // The pointer starts in the middle, as at the computer (udev.rs).
    state.screen_pointer_to((f64::from(width) / 2.0, f64::from(height) / 2.0).into(), 0);
    // desktop.log, in memory, kept small (log_cap.rs).
    state.start_log_cap();
    if greeter {
        state.start_session_bus();
        state.show_screen(crate::screens::ScreenKind::Greeter);
    } else {
        state.start_session();
        state.start_xwayland();
        // The person's light or dark choice and colours, followed while
        // running, as at the computer (udev.rs).
        if let Some(fd) = crate::ui::settings::watch() {
            use std::os::fd::AsFd;
            let _ = event_loop.handle().insert_source(Generic::new(fd, Interest::READ, LoopMode::Level), |_, fd, data| {
                crate::ui::settings::drain(fd.as_fd());
                if crate::ui::settings::reload() {
                    data.redraw();
                }
                Ok(PostAction::Continue)
            });
        }
    }

    // The control socket: the remote desktop server connects here.
    let sock = dir.join("control.sock");
    let _ = std::fs::remove_file(&sock);
    let listener = match UnixListener::bind(&sock) {
        Ok(l) => l,
        Err(e) => {
            warn!("the remote control socket: {e}");
            return;
        }
    };
    let _ = std::fs::set_permissions(&sock, std::os::unix::fs::PermissionsExt::from_mode(0o600));
    listener.set_nonblocking(true).ok();
    event_loop
        .handle()
        .insert_source(Generic::new(listener, Interest::READ, LoopMode::Level), |_, l, data| {
            if let Ok((stream, _)) = unsafe { l.get_mut() }.accept() {
                data.remote_client(stream);
            }
            Ok(PostAction::Continue)
        })
        .expect("the control socket");
    info!(width, height, "remote desktop compositor ready");

    let mut dh = state.display_handle.clone();
    let mut windows = 0;
    // A fault in one pass is logged and the desktop carries on, with the
    // person's programs (as at the computer, udev.rs); faults that keep
    // coming end it.
    let mut faults: std::collections::VecDeque<Instant> = std::collections::VecDeque::new();
    while state.running.load(Ordering::SeqCst) {
        let pass = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), ()> {
            event_loop.dispatch(Some(Duration::from_millis(500)), &mut state).map_err(|_| ())?;
            state.space.refresh();
            state.popups.cleanup();
            let now = state.space.elements().count();
            if now != windows {
                windows = now;
                state.needs_redraw = true;
            }
            state.after_dispatch();
            if std::mem::take(&mut state.needs_redraw) {
                state.backend_data.pending = true;
            }
            if state.backend_data.pending && !state.backend_data.waiting {
                state.render_remote();
            }
            let _ = dh.flush_clients();
            Ok(())
        }));
        match pass {
            Ok(Ok(())) => {}
            Ok(Err(())) => state.running.store(false, Ordering::SeqCst),
            Err(fault) => {
                let now = Instant::now();
                faults.push_back(now);
                while faults.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(10)) {
                    faults.pop_front();
                }
                if faults.len() > 5 {
                    error!("the remote desktop's compositor keeps failing: ending the session");
                    std::panic::resume_unwind(fault);
                }
                let what = fault.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| fault.downcast_ref::<String>().cloned()).unwrap_or_default();
                error!("an event's handling failed ({what}); the desktop carries on");
                state.needs_redraw = true;
            }
        }
        if greeter && state.backend_data.alone_since.is_some_and(|t| t.elapsed() > GREETER_ALONE) {
            info!("nobody is connected: the remote sign-in screen ends");
            state.running.store(false, Ordering::SeqCst);
        }
    }
    // Gone with the desktop: it is how others see whether one is running.
    let _ = std::fs::remove_file(&sock);
}

impl AnvilState<HeadlessData> {
    fn remote_client(&mut self, stream: UnixStream) {
        let reader = match stream.try_clone() {
            Ok(r) => r,
            Err(_) => return,
        };
        let mut w = stream;
        let _ = writeln!(w, "size {} {}", self.backend_data.width, self.backend_data.height);
        self.backend_data.client = Some(w);
        self.backend_data.client_id += 1;
        self.backend_data.alone_since = None;
        let id = self.backend_data.client_id;
        self.backend_data.waiting = false;
        self.backend_data.drawn = false;
        self.backend_data.pending = true;
        info!("remote desktop server connected");
        let _ = reader.set_nonblocking(true);
        self.backend_data.partial.clear();
        let _ = self.handle.insert_source(Generic::new(reader, Interest::READ, LoopMode::Level), move |_, r, data| {
            let r = unsafe { r.get_mut() };
            let mut buf = [0u8; 4096];
            loop {
                match r.read(&mut buf) {
                    Ok(0) => {
                        info!("remote desktop server left");
                        if data.backend_data.client_id == id {
                            data.backend_data.client = None;
                            data.backend_data.alone_since = Some(Instant::now());
                            data.release_all_keys();
                        }
                        return Ok(PostAction::Remove);
                    }
                    Ok(_) if data.backend_data.client_id != id => continue,
                    Ok(n) => {
                        data.backend_data.partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                        while let Some(i) = data.backend_data.partial.find('\n') {
                            let line: String = data.backend_data.partial.drain(..=i).collect();
                            data.remote_line(line.trim());
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(PostAction::Continue),
                    Err(_) => {
                        if data.backend_data.client_id == id {
                            data.backend_data.client = None;
                            data.backend_data.alone_since = Some(Instant::now());
                        }
                        return Ok(PostAction::Remove);
                    }
                }
            }
        });
    }

    fn remote_line(&mut self, line: &str) {
        let time = self.backend_data.started.elapsed().as_micros() as u64;
        let f: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        match f.first().copied() {
            Some("ack") => {
                self.backend_data.waiting = false;
            }
            Some("key") => {
                let event = RemoteKey { time, code: num(1) as u32, pressed: num(2) != 0.0 };
                self.process_input_event_windowed::<RemoteInput>(InputEvent::Keyboard { event }, OUTPUT);
            }
            Some("move") => {
                let event = RemoteMove { time, x: num(1), y: num(2), width: f64::from(self.backend_data.width), height: f64::from(self.backend_data.height) };
                self.process_input_event_windowed::<RemoteInput>(InputEvent::PointerMotionAbsolute { event }, OUTPUT);
            }
            Some("button") => {
                let event = RemoteButton { time, code: num(1) as u32, pressed: num(2) != 0.0 };
                self.process_input_event_windowed::<RemoteInput>(InputEvent::PointerButton { event }, OUTPUT);
            }
            Some("wheel") => {
                let event = RemoteAxis { time, vertical: num(1), horizontal: num(2) };
                self.process_input_event_windowed::<RemoteInput>(InputEvent::PointerAxis { event }, OUTPUT);
            }
            // (The server ends a sign-in screen nobody needs any more.)
            Some("quit") if self.greeter => self.running.store(false, Ordering::SeqCst),
            Some("size") => self.resize_remote(num(1) as i32, num(2) as i32),
            _ => {}
        }
        self.needs_redraw = true;
    }

    /// Another size for the desktop: a new picture, and the taskbar and
    /// windows fitted to it as when a screen's mode changes.
    fn resize_remote(&mut self, width: i32, height: i32) {
        if !(640..=3840).contains(&width) || !(480..=2160).contains(&height) {
            return;
        }
        if (width, height) != (self.backend_data.width, self.backend_data.height) {
            let Some(output) = self.space.outputs().find(|o| o.name() == OUTPUT).cloned() else { return };
            let bytes = (width * height * 4) as usize;
            let bits = match map_frame(&remote_dir().join("frame"), bytes) {
                Ok(b) => b,
                Err(e) => {
                    warn!("the remote frame at {width}x{height}: {e}");
                    return;
                }
            };
            let d = &mut self.backend_data;
            d.frame = frame_image(bits, width, height);
            let old = std::mem::replace(&mut d.mapped, (bits, bytes));
            // Nothing points into the old picture now.
            unsafe { libc::munmap(old.0.cast(), old.1) };
            (d.width, d.height) = (width, height);
            let mode = Mode { size: (width, height).into(), refresh: 60_000 };
            output.change_current_state(Some(mode), None, None, None);
            output.set_preferred(mode);
            self.backend_data.damage = OutputDamageTracker::from_output(&output);
            self.backend_data.drawn = false;
            crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
            // (Bottom to top, and put back in that order: maximising raises.)
            let windows: Vec<_> = self.space.elements().cloned().collect();
            let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
            for w in windows.iter().filter(|w| w.is_maximized()) {
                self.maximize(w);
            }
            for w in &windows {
                self.space.raise_element(w, Some(crate::focus::KeyboardFocusTarget::from(w.clone())) == focused);
            }
            info!(width, height, "the remote desktop has another size");
        }
        self.backend_data.waiting = false;
        self.backend_data.pending = true;
        let (w, h) = (self.backend_data.width, self.backend_data.height);
        if let Some(c) = self.backend_data.client.as_mut() {
            let _ = writeln!(c, "size {w} {h}");
        }
    }

    /// Draws what changed into the frame and tells the client where.
    fn render_remote(&mut self) {
        let Some(output) = self.space.outputs().find(|o| o.name() == OUTPUT).cloned() else { return };
        self.backend_data.pending = false;
        self.pre_repaint(&output, self.clock.now());
        if let (Some(s), Some(g)) = (&self.screen, self.space.output_geometry(&output)) {
            s.ui.set_size(g.size.w as u32, g.size.h as u32);
        }
        if let (Some(p), Some(g)) = (&self.prompt, self.space.output_geometry(&output)) {
            p.ui.set_size(g.size.w as u32, g.size.h as u32);
        }
        let scale = Scale::from(output.current_scale().fractional_scale());
        let now: Duration = self.clock.now().into();
        let image = self.backend_data.cursor.get_image(1, now);
        let hotspot: smithay::utils::Point<i32, smithay::utils::Logical> = (image.xhot as i32, image.yhot as i32).into();
        let buffer = match self.backend_data.pointer_images.iter().find(|(i, _)| *i == image) {
            Some((_, b)) => b.clone(),
            None => {
                let b = MemoryRenderBuffer::from_slice(&image.pixels_rgba, Fourcc::Argb8888, (image.width as i32, image.height as i32), 1, Transform::Normal, None);
                self.backend_data.pointer_images.push((image, b.clone()));
                b
            }
        };
        let pointer_at = self.pointer.current_location();
        let HeadlessData { renderer, frame, damage, pointer_element, drawn, .. } = &mut self.backend_data;
        let mut top: Vec<CustomRenderElements<PixmanRenderer>> = Vec::new();
        if !matches!(self.cursor_status, CursorImageStatus::Hidden) {
            pointer_element.set_buffer(buffer);
            pointer_element.set_status(self.cursor_status.clone());
            top.extend(pointer_element.render_elements(renderer, (pointer_at - hotspot.to_f64()).to_physical(scale).to_i32_round(), scale, 1.0));
        }
        let overlay = match (&self.screen, &self.prompt, &self.switcher) {
            (Some(s), _, _) => s.ui.element(renderer, (0, 0).into(), 1.0),
            (None, Some(p), _) => p.ui.element(renderer, (0, 0).into(), 1.0),
            (None, None, Some(w)) => w.ui.element(renderer, (0, 0).into(), 1.0),
            _ => None,
        };
        let below: Vec<CustomRenderElements<PixmanRenderer>> = overlay.into_iter().map(CustomRenderElements::Overlay).collect();
        // Alt+Tab's window pictures.
        let thumbs: Vec<_> = match (&self.screen, &self.prompt, &self.switcher) {
            (None, None, Some(w)) => w.windows.iter().cloned().zip(w.thumbs.iter().copied()).collect(),
            _ => Vec::new(),
        };
        let (elements, clear) = crate::render::output_elements_with(&output, &self.space, top, &thumbs, below, renderer, false);
        let age = if *drawn { 1 } else { 0 };
        let mut target = match renderer.bind(frame) {
            Ok(t) => t,
            Err(e) => {
                warn!("binding the remote frame: {e:?}");
                return;
            }
        };
        let result = damage.render_output(renderer, &mut target, age, &elements, clear);
        drop(target);
        let (rects, states) = match result {
            Ok(r) => (r.damage.cloned().unwrap_or_default(), r.states),
            Err(e) => {
                warn!("drawing the remote frame: {e:?}");
                return;
            }
        };
        *drawn = true;
        let feedback = take_presentation_feedback(&output, &self.space, &states);
        drop(feedback);
        self.post_repaint(&output, now, None, &states);
        if rects.is_empty() {
            return;
        }
        if let Some(c) = self.backend_data.client.as_mut() {
            let mut text = String::new();
            for r in &rects {
                text.push_str(&format!("frame {} {} {} {}\n", r.loc.x, r.loc.y, r.size.w, r.size.h));
            }
            text.push_str("done\n");
            if c.write_all(text.as_bytes()).is_ok() {
                self.backend_data.waiting = true;
            } else {
                self.backend_data.client = None;
            }
        }
    }
}
