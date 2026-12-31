//! transom-portal's capture thread (docs/screen-sharing.md, "Delivery").
//!
//! One thread holds the portal's Wayland connection to the compositor
//! (transom_capture_v1 for the picker, ext-image-copy-capture-v1 for the
//! frames) and every PipeWire stream, in one poll loop, as
//! xdg-desktop-portal-cosmic and -wlr do: the compositor draws, this
//! process allocates the buffers and runs PipeWire, so no PipeWire code
//! runs in the compositor.
//!
//! - Buffers are PipeWire's, allocated here (ALLOC_BUFFERS): linear
//!   dmabufs from GBM on the compositor's render GPU when the format was
//!   negotiated with a modifier, memfds otherwise; each is handed to the
//!   compositor as a wl_buffer, so a frame is drawn straight into the
//!   buffer the consumer reads (no copy here).
//! - Frames: this stream drives (DRIVER). A frame is asked for when the
//!   last one is out and the frame interval (the negotiated maximum
//!   rate, 30 by default) has passed; the compositor answers when the
//!   screen changes, so an idle screen sends nothing.
//! - PipeWire callbacks only record what happened (and fill in a new
//!   buffer's memory); the loop acts on it after each iteration, so no
//!   state is borrowed twice and listeners are dropped before their streams
//!   (pipewire-rs issues #109, #123).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::spa;
use transom_protocols::client::capture::{
    transom_capture_pick_v1::{self, TransomCapturePickV1},
    transom_capture_v1::TransomCaptureV1,
};
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer::WlBuffer, wl_registry::WlRegistry, wl_shm::{self, WlShm}, wl_shm_pool::WlShmPool},
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{self, ZwpLinuxBufferParamsV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};

use super::formats::{self, Constraints};

/// One choice on the picker.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    pub token: u32,
    pub kind: u32,
    pub name: String,
    pub rect: (i32, i32, i32, i32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PickAnswer {
    Sources(Vec<Chosen>),
    Color(u32, u32, u32),
    Cancelled,
    Failed(String),
}

/// A stream ready for the app.
#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub id: u64,
    pub node_id: u32,
}

/// A screenshot from the portal's snip view, RGBA.
#[derive(Debug, Clone)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub enum Command {
    Pick { app: String, purpose: u32, kinds: u32, flags: u32, reply: async_channel::Sender<PickAnswer> },
    /// `app_id`: the app's id as xdg-desktop-portal gave it ("" for a
    /// program that isn't a Flatpak app), put on the stream's node so the
    /// session manager can let only that app's portal connections see it.
    Start { token: u32, cursors: bool, app_id: String, reply: async_channel::Sender<Result<StreamInfo, String>> },
    Stop { id: u64 },
    Shot { token: u32, reply: async_channel::Sender<Result<Shot, String>> },
}

/// The handle the D-Bus side holds.
#[derive(Clone)]
pub struct Capture {
    tx: mpsc::Sender<Command>,
    wake: std::sync::Arc<UnixStream>,
}

impl Capture {
    /// Starts the thread. `ended` is called with a stream's id when it
    /// ends by itself (Stop on the taskbar, the window closed, the
    /// consumer gone).
    pub fn start(ended: impl Fn(u64) + Send + 'static) -> Result<Capture, String> {
        let (tx, rx) = mpsc::channel();
        let (a, b) = UnixStream::pair().map_err(|e| e.to_string())?;
        a.set_nonblocking(true).ok();
        b.set_nonblocking(true).ok();
        std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || {
                if let Err(e) = run(rx, b, Box::new(ended)) {
                    eprintln!("transom-portal: screen capture stopped: {e}");
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Capture { tx, wake: std::sync::Arc::new(a) })
    }

    pub fn send(&self, c: Command) {
        use std::io::Write;
        if self.tx.send(c).is_ok() {
            let _ = (&*self.wake).write(&[1]);
        }
    }
}

/// What PipeWire's callbacks recorded, acted on by the loop.
enum PwEvent {
    State(pw::stream::StreamState),
    Format { max_fps: u32 },
    Added { buffer: *mut pw::sys::pw_buffer, fd: OwnedFd, stride: u32, offset: u32, dmabuf: Option<(u32, u64)>, shm: u32 },
    Removed(*mut pw::sys::pw_buffer),
}

/// Shared between a stream's callbacks and the loop.
struct Shared {
    events: RefCell<Vec<PwEvent>>,
    /// Chosen format: (DRM code, wl_shm code, dmabuf?) and size.
    format: RefCell<Option<(u32, u32, bool, u32, u32)>>,
    gbm: Option<gbm::Device<std::fs::File>>,
}

struct Buf {
    pw: *mut pw::sys::pw_buffer,
    wl: WlBuffer,
}

struct Stream {
    id: u64,
    session: ExtImageCopyCaptureSessionV1,
    pending: Constraints,
    cons: Option<Constraints>,
    pw: Option<pw::stream::StreamRc>,
    listener: Option<pw::stream::StreamListener<Rc<Shared>>>,
    shared: Option<Rc<Shared>>,
    bufs: Vec<Buf>,
    in_flight: Option<(ExtImageCopyCaptureFrameV1, *mut pw::sys::pw_buffer)>,
    last_frame: Option<Instant>,
    fps: u32,
    streaming: bool,
    reply: Option<async_channel::Sender<Result<StreamInfo, String>>>,
    ended: bool,
    seq: u64,
    app_id: String,
}

/// A screenshot in progress.
struct ShotJob {
    session: ExtImageCopyCaptureSessionV1,
    pending: Constraints,
    memfd: Option<(OwnedFd, WlBuffer, u32, u32, u32, u32)>,
    frame: Option<ExtImageCopyCaptureFrameV1>,
    reply: async_channel::Sender<Result<Shot, String>>,
}

struct PickJob {
    sources: Vec<Chosen>,
    color: Option<(u32, u32, u32)>,
    reply: async_channel::Sender<PickAnswer>,
    obj: TransomCapturePickV1,
}

struct Cap {
    core: pw::core::CoreRc,
    capture: TransomCaptureV1,
    manager: ExtImageCopyCaptureManagerV1,
    shm: WlShm,
    dmabuf: Option<ZwpLinuxDmabufV1>,
    next: u64,
    picks: HashMap<u64, PickJob>,
    streams: Vec<Stream>,
    shots: HashMap<u64, ShotJob>,
    /// Ids of streams that ended (for the D-Bus side).
    ended: Vec<u64>,
}

/// Makes an anonymous shared memory file of `size` bytes.
fn memfd(size: usize) -> Option<OwnedFd> {
    let fd = unsafe { libc::memfd_create(c"transom-screencast".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    (unsafe { libc::ftruncate(fd.as_raw_fd(), size as libc::off_t) } == 0).then_some(fd)
}

/// The render node for a dev_t (from the compositor's dmabuf_device).
fn render_node(dev: u64) -> Option<std::fs::File> {
    let (maj, min) = (libc::major(dev as libc::dev_t), libc::minor(dev as libc::dev_t));
    let dir = std::fs::read_dir(format!("/sys/dev/char/{maj}:{min}/device/drm")).ok()?;
    let name = dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with("renderD"))?;
    std::fs::OpenOptions::new().read(true).write(true).open(format!("/dev/dri/{name}")).ok()
}

/// Whether a negotiated format pod names a modifier (a dmabuf format).
fn has_modifier(param: &spa::pod::Pod) -> bool {
    use spa::pod::{deserialize::PodDeserializer, Value};
    match PodDeserializer::deserialize_any_from(param.as_bytes()) {
        Ok((_, Value::Object(o))) => o.properties.iter().any(|p| p.key == spa::param::format::FormatProperties::VideoModifier.as_raw()),
        _ => false,
    }
}

fn run(rx: mpsc::Receiver<Command>, wake: UnixStream, on_ended: Box<dyn Fn(u64) + Send>) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| format!("PipeWire: {e}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| format!("PipeWire: {e}"))?;
    let core = context.connect_rc(None).map_err(|e| format!("PipeWire: {e}"))?;

    // Started by D-Bus, this program may lack the session's display.
    for (k, v) in transom_ui::session_env() {
        if std::env::var_os(&k).is_none() {
            unsafe { std::env::set_var(k, v) };
        }
    }
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<Cap>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let capture: TransomCaptureV1 = globals.bind(&qh, 1..=1, ()).map_err(|_| "the compositor doesn't offer screen capture to this program".to_string())?;
    let manager: ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|_| "no ext-image-copy-capture".to_string())?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).map_err(|_| "no wl_shm".to_string())?;
    let dmabuf: Option<ZwpLinuxDmabufV1> = globals.bind(&qh, 3..=4, ()).ok();
    let mut cap = Cap { core: core.clone(), capture, manager, shm, dmabuf, next: 0, picks: HashMap::new(), streams: Vec::new(), shots: HashMap::new(), ended: Vec::new() };

    loop {
        // Commands from D-Bus.
        let mut b = [0u8; 64];
        while (&wake).read(&mut b).is_ok_and(|n| n > 0) {}
        while let Ok(c) = rx.try_recv() {
            cap.command(c, &qh);
        }
        // PipeWire's recorded events, then frames due.
        cap.pipewire_events(&qh);
        cap.tick(&qh);
        for id in cap.ended.drain(..) {
            on_ended(id);
        }
        conn.flush().map_err(|e| format!("Wayland: {e}"))?;

        // Wait for Wayland, PipeWire, a command or the next frame.
        queue.dispatch_pending(&mut cap).map_err(|e| format!("Wayland: {e}"))?;
        let guard = match queue.prepare_read() {
            Some(g) => g,
            None => continue,
        };
        let timeout = cap.next_due().map_or(-1, |d| d.as_millis().min(1000) as i32);
        let pw_fd: BorrowedFd<'_> = mainloop.loop_().fd();
        let mut fds = [
            libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: pw_fd.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: wake.as_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 3, timeout) };
        if n > 0 && fds[0].revents & libc::POLLIN != 0 {
            guard.read().map_err(|e| format!("Wayland: {e}"))?;
        } else {
            drop(guard);
        }
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            return Err("the compositor went away".into());
        }
        queue.dispatch_pending(&mut cap).map_err(|e| format!("Wayland: {e}"))?;
        if n > 0 && fds[1].revents != 0 {
            mainloop.loop_().iterate(pw::loop_::Timeout::None);
        }
    }
}

impl Cap {
    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn command(&mut self, c: Command, qh: &QueueHandle<Cap>) {
        match c {
            Command::Pick { app, purpose, kinds, flags, reply } => {
                let id = self.id();
                use transom_protocols::client::capture::transom_capture_v1::{Flags, Kinds, Purpose};
                let purpose = Purpose::try_from(purpose).unwrap_or(Purpose::Screencast);
                let obj = self.capture.pick(app, purpose, Kinds::from_bits_truncate(kinds), Flags::from_bits_truncate(flags), qh, id);
                self.picks.insert(id, PickJob { sources: Vec::new(), color: None, reply, obj });
            }
            Command::Start { token, cursors, app_id, reply } => {
                let id = self.id();
                let source = self.capture.create_source(token, qh, ());
                let opts = if cursors { Options::PaintCursors } else { Options::empty() };
                let session = self.manager.create_session(&source, opts, qh, id);
                // The session keeps the share; the source isn't needed now.
                source.destroy();
                self.streams.push(Stream { id, session, pending: Constraints::default(), cons: None, pw: None, listener: None, shared: None, bufs: Vec::new(), in_flight: None, last_frame: None, fps: formats::max_fps(), streaming: false, reply: Some(reply), ended: false, seq: 0, app_id });
            }
            Command::Stop { id } => self.end_stream(id, false),
            Command::Shot { token, reply } => {
                let id = self.id();
                let source = self.capture.create_source(token, qh, ());
                let session = self.manager.create_session(&source, Options::empty(), qh, id | SHOT_BIT);
                source.destroy();
                self.shots.insert(id | SHOT_BIT, ShotJob { session, pending: Constraints::default(), memfd: None, frame: None, reply });
            }
        }
    }
}

/// Session and frame ids of screenshots carry this bit.
const SHOT_BIT: u64 = 1 << 62;

impl Cap {
    /// A session's constraints are complete: make its PipeWire stream, or
    /// renegotiate the size.
    fn constraints_done(&mut self, id: u64, qh: &QueueHandle<Cap>) {
        let Some(i) = self.streams.iter().position(|s| s.id == id) else { return };
        let c = self.streams[i].pending.clone();
        let changed = self.streams[i].cons.as_ref() != Some(&c);
        self.streams[i].cons = Some(c.clone());
        if self.streams[i].pw.is_none() {
            if let Err(e) = self.make_stream(i) {
                eprintln!("transom-portal: stream: {e}");
                if let Some(r) = self.streams[i].reply.take() {
                    let _ = r.send_blocking(Err(e));
                }
                self.end_stream(id, true);
            }
        } else if changed {
            // A new size (a window resized, a screen's mode changed): the
            // stream offers its formats again at the new size.
            let s = &self.streams[i];
            let params = formats::format_params(&c, formats::max_fps(), s.fps);
            if let Some(pws) = &s.pw {
                let _ = pws.update_params(&mut formats::pods(&params));
            }
        }
        let _ = qh;
    }

    fn make_stream(&mut self, i: usize) -> Result<(), String> {
        let core = self.core.clone();
        let s = &mut self.streams[i];
        let c = s.cons.clone().unwrap_or_default();
        let gbm = if !c.linear_dmabuf().is_empty() { c.dmabuf_dev.and_then(render_node).and_then(|f| gbm::Device::new(f).ok()) } else { None };
        // Without a GBM device, only shm is offered.
        let mut offer = c.clone();
        if gbm.is_none() {
            offer.dmabuf_dev = None;
        }
        let shared = Rc::new(Shared { events: RefCell::new(Vec::new()), format: RefCell::new(None), gbm });
        let props = pw::properties::properties! {
            *pw::keys::MEDIA_CLASS => "Video/Source",
            *pw::keys::NODE_NAME => "transom-screencast",
            *pw::keys::NODE_DESCRIPTION => "Transom screen sharing",
            // Whose share it is: Transom's WirePlumber rule lets only the
            // portal connections made for this app see it
            // (recipes/wireplumber/transom-portal-share.lua).
            "transom.share.app-id" => s.app_id.as_str(),
        };
        let stream = pw::stream::StreamRc::new(core, "transom-screencast", props).map_err(|e| e.to_string())?;
        let listener = stream
            .add_local_listener_with_user_data(shared.clone())
            .state_changed(|_, sh, _, new| sh.events.borrow_mut().push(PwEvent::State(new)))
            .param_changed(|stream, sh, id, param| {
                let Some(param) = param else { return };
                if id != spa::param::ParamType::Format.as_raw() {
                    return;
                }
                let mut info = spa::param::video::VideoInfoRaw::new();
                if info.parse(param).is_err() {
                    return;
                }
                let Some((drm, shm)) = formats::drm_of(info.format()) else { return };
                let dmabuf = has_modifier(param) && sh.gbm.is_some();
                let (w, h) = (info.size().width, info.size().height);
                *sh.format.borrow_mut() = Some((drm, shm, dmabuf, w, h));
                let mf = info.max_framerate();
                let max_fps = if mf.denom > 0 && mf.num > 0 { (mf.num / mf.denom).max(1) } else { formats::max_fps() };
                sh.events.borrow_mut().push(PwEvent::Format { max_fps });
                let params = [formats::buffer_params(w, h, dmabuf), formats::header_meta_param()];
                let _ = stream.update_params(&mut formats::pods(&params));
            })
            .add_buffer(|_, sh, buffer| {
                if let Some(e) = unsafe { fill_new_buffer(sh, buffer) } {
                    sh.events.borrow_mut().push(e);
                }
            })
            .remove_buffer(|_, sh, buffer| {
                unsafe { forget_buffer(buffer) };
                sh.events.borrow_mut().push(PwEvent::Removed(buffer));
            })
            .register()
            .map_err(|e| e.to_string())?;
        let params = formats::format_params(&offer, formats::max_fps(), s.fps);
        stream
            .connect(spa::utils::Direction::Output, None, pw::stream::StreamFlags::DRIVER | pw::stream::StreamFlags::ALLOC_BUFFERS, &mut formats::pods(&params))
            .map_err(|e| e.to_string())?;
        s.pw = Some(stream);
        s.listener = Some(listener);
        s.shared = Some(shared);
        Ok(())
    }

    /// Acts on what PipeWire's callbacks recorded.
    fn pipewire_events(&mut self, qh: &QueueHandle<Cap>) {
        let mut ending = Vec::new();
        for i in 0..self.streams.len() {
            let Some(sh) = self.streams[i].shared.clone() else { continue };
            let events: Vec<PwEvent> = std::mem::take(&mut *sh.events.borrow_mut());
            for e in events {
                let s = &mut self.streams[i];
                match e {
                    PwEvent::State(st) => match st {
                        pw::stream::StreamState::Paused => {
                            s.streaming = false;
                            if let (Some(r), Some(pws)) = (s.reply.take(), &s.pw) {
                                let _ = r.send_blocking(Ok(StreamInfo { id: s.id, node_id: pws.node_id() }));
                            }
                        }
                        pw::stream::StreamState::Streaming => s.streaming = true,
                        pw::stream::StreamState::Error(msg) => {
                            eprintln!("transom-portal: stream {}: {msg}", s.id);
                            ending.push(s.id);
                        }
                        pw::stream::StreamState::Unconnected => ending.push(s.id),
                        _ => {}
                    },
                    PwEvent::Format { max_fps, .. } => {
                        s.fps = max_fps.min(formats::max_fps());
                    }
                    PwEvent::Added { buffer, fd, stride, offset, dmabuf, shm } => {
                        let Some(c) = &s.cons else { continue };
                        let (w, h) = (c.width as i32, c.height as i32);
                        let wl = match (dmabuf, &self.dmabuf) {
                            (Some((fourcc, modifier)), Some(d)) => {
                                let params = d.create_params(qh, ());
                                params.add(fd.as_fd(), 0, offset, stride, (modifier >> 32) as u32, modifier as u32);
                                let wl = params.create_immed(w, h, fourcc, zwp_linux_buffer_params_v1::Flags::empty(), qh, ());
                                params.destroy();
                                wl
                            }
                            _ => {
                                let pool = self.shm.create_pool(fd.as_fd(), (stride as i32) * h, qh, ());
                                let fmt = wl_shm::Format::try_from(shm).unwrap_or(wl_shm::Format::Xrgb8888);
                                let wl = pool.create_buffer(0, w, h, stride as i32, fmt, qh, ());
                                pool.destroy();
                                wl
                            }
                        };
                        // The fd PipeWire holds stays; this copy was for the
                        // compositor and closes here.
                        drop(fd);
                        s.bufs.push(Buf { pw: buffer, wl });
                    }
                    PwEvent::Removed(buffer) => {
                        if s.in_flight.as_ref().is_some_and(|(_, b)| *b == buffer) {
                            if let Some((f, _)) = s.in_flight.take() {
                                f.destroy();
                            }
                        }
                        if let Some(j) = s.bufs.iter().position(|b| b.pw == buffer) {
                            s.bufs.remove(j).wl.destroy();
                        }
                    }
                }
            }
        }
        for id in ending {
            self.end_stream(id, true);
        }
    }

    /// Asks for frames that are due.
    fn tick(&mut self, qh: &QueueHandle<Cap>) {
        let now = Instant::now();
        for s in self.streams.iter_mut().filter(|s| s.streaming && !s.ended && s.in_flight.is_none()) {
            if s.last_frame.is_some_and(|t| now.duration_since(t) < formats::interval(s.fps)) {
                continue;
            }
            let Some(pws) = &s.pw else { continue };
            let raw = unsafe { pws.dequeue_raw_buffer() };
            if raw.is_null() {
                continue;
            }
            let Some(b) = s.bufs.iter().find(|b| b.pw == raw) else {
                // Not ours yet (its wl_buffer isn't made): give it back.
                unsafe { return_unused(pws, raw) };
                continue;
            };
            let Some(c) = &s.cons else { continue };
            let frame = s.session.create_frame(qh, s.id);
            frame.attach_buffer(&b.wl);
            frame.damage_buffer(0, 0, c.width as i32, c.height as i32);
            frame.capture();
            s.in_flight = Some((frame, raw));
        }
    }

    /// When the next frame is due (for the poll timeout).
    fn next_due(&self) -> Option<Duration> {
        let now = Instant::now();
        self.streams
            .iter()
            .filter(|s| s.streaming && s.in_flight.is_none())
            .map(|s| s.last_frame.map_or(Duration::ZERO, |t| formats::interval(s.fps).saturating_sub(now.duration_since(t))))
            .min()
    }

    fn frame_done(&mut self, id: u64, ok: bool, stopped: bool) {
        let Some(s) = self.streams.iter_mut().find(|s| s.id == id) else { return };
        let Some((frame, raw)) = s.in_flight.take() else { return };
        frame.destroy();
        let (Some(pws), Some(c)) = (&s.pw, &s.cons) else { return };
        s.seq += 1;
        unsafe { finish_buffer(raw, c.width * 4, c.height, ok, s.seq) };
        unsafe { pws.queue_raw_buffer(raw) };
        if ok {
            s.last_frame = Some(Instant::now());
        }
        if stopped {
            self.end_stream(id, true);
        }
    }

    /// Ends a stream: its PipeWire stream disconnects (the app sees it
    /// end), its objects go. `by_itself`: not asked by the portal session
    /// (the D-Bus side is told).
    fn end_stream(&mut self, id: u64, by_itself: bool) {
        let Some(i) = self.streams.iter().position(|s| s.id == id) else { return };
        let mut s = self.streams.remove(i);
        s.ended = true;
        if let Some(r) = s.reply.take() {
            let _ = r.send_blocking(Err("the share ended before it started".into()));
        }
        if let Some((f, _)) = s.in_flight.take() {
            f.destroy();
        }
        // The listener first, then the stream (pipewire-rs #123).
        drop(s.listener.take());
        if let Some(pws) = s.pw.take() {
            let _ = pws.disconnect();
            drop(pws);
        }
        for b in s.bufs.drain(..) {
            b.wl.destroy();
        }
        s.session.destroy();
        if by_itself {
            self.ended.push(id);
        }
    }
}

/// Fills a new PipeWire buffer's memory: a GBM dmabuf or a memfd.
///
/// # Safety
/// `buffer` is the pw_buffer PipeWire just made for this stream.
unsafe fn fill_new_buffer(sh: &Shared, buffer: *mut pw::sys::pw_buffer) -> Option<PwEvent> {
    use spa::sys as s;
    let (drm, shm, dmabuf, w, h) = (*sh.format.borrow())?;
    let b = unsafe { (*buffer).buffer };
    if b.is_null() || unsafe { (*b).n_datas } < 1 {
        return None;
    }
    let d = unsafe { &mut *(*b).datas };
    if dmabuf {
        let dev = sh.gbm.as_ref()?;
        let fmt = gbm::Format::try_from(drm).ok()?;
        let bo = dev.create_buffer_object_with_modifiers2::<()>(w, h, fmt, [gbm::Modifier::Linear].into_iter(), gbm::BufferObjectFlags::RENDERING).ok()?;
        let fd = bo.fd_for_plane(0).ok()?;
        let stride = bo.stride_for_plane(0);
        let offset = bo.offset(0);
        let copy = fd.try_clone().ok()?;
        d.type_ = s::SPA_DATA_DmaBuf;
        d.flags = s::SPA_DATA_FLAG_READWRITE;
        d.fd = fd.into_raw_fd_compat();
        d.mapoffset = 0;
        d.maxsize = stride * h + offset;
        d.data = std::ptr::null_mut();
        if !d.chunk.is_null() {
            unsafe {
                (*d.chunk).offset = offset;
                (*d.chunk).stride = stride as i32;
                (*d.chunk).size = stride * h;
            }
        }
        // The bo itself can go: the dmabuf keeps the memory.
        drop(bo);
        Some(PwEvent::Added { buffer, fd: copy, stride, offset, dmabuf: Some((drm, formats::DRM_MOD_LINEAR)), shm })
    } else {
        let stride = w * 4;
        let size = (stride * h) as usize;
        let fd = memfd(size)?;
        let copy = fd.try_clone().ok()?;
        d.type_ = s::SPA_DATA_MemFd;
        d.flags = s::SPA_DATA_FLAG_READWRITE;
        d.fd = fd.into_raw_fd_compat();
        d.mapoffset = 0;
        d.maxsize = size as u32;
        d.data = std::ptr::null_mut();
        if !d.chunk.is_null() {
            unsafe {
                (*d.chunk).offset = 0;
                (*d.chunk).stride = stride as i32;
                (*d.chunk).size = size as u32;
            }
        }
        Some(PwEvent::Added { buffer, fd: copy, stride, offset: 0, dmabuf: None, shm })
    }
}

trait IntoRawCompat {
    fn into_raw_fd_compat(self) -> i64;
}
impl IntoRawCompat for OwnedFd {
    fn into_raw_fd_compat(self) -> i64 {
        use std::os::fd::IntoRawFd;
        self.into_raw_fd() as i64
    }
}

/// Closes the memory a buffer was given (PipeWire doesn't: it was ours).
///
/// # Safety
/// `buffer` is a pw_buffer of this stream being removed.
unsafe fn forget_buffer(buffer: *mut pw::sys::pw_buffer) {
    let b = unsafe { (*buffer).buffer };
    if b.is_null() || unsafe { (*b).n_datas } < 1 {
        return;
    }
    let d = unsafe { &mut *(*b).datas };
    if d.fd >= 0 {
        unsafe { libc::close(d.fd as i32) };
        d.fd = -1;
    }
}

/// Marks a filled buffer (or a failed one, corrupted) before it is queued.
///
/// # Safety
/// `buffer` is a dequeued pw_buffer of this stream.
unsafe fn finish_buffer(buffer: *mut pw::sys::pw_buffer, stride: u32, height: u32, ok: bool, seq: u64) {
    use spa::sys as s;
    let b = unsafe { (*buffer).buffer };
    if b.is_null() || unsafe { (*b).n_datas } < 1 {
        return;
    }
    let d = unsafe { &mut *(*b).datas };
    if !d.chunk.is_null() {
        unsafe {
            if d.type_ != s::SPA_DATA_DmaBuf {
                (*d.chunk).offset = 0;
                (*d.chunk).stride = stride as i32;
            }
            (*d.chunk).size = if ok { stride * height } else { 0 };
            (*d.chunk).flags = if ok { 0 } else { s::SPA_CHUNK_FLAG_CORRUPTED as i32 };
        }
    }
    let h = unsafe { s::spa_buffer_find_meta_data(b, s::SPA_META_Header, std::mem::size_of::<s::spa_meta_header>()) } as *mut s::spa_meta_header;
    if !h.is_null() {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        unsafe {
            (*h).pts = ts.tv_sec * 1_000_000_000 + ts.tv_nsec;
            (*h).flags = if ok { 0 } else { s::SPA_META_HEADER_FLAG_CORRUPTED };
            (*h).seq = seq;
            (*h).dts_offset = 0;
        }
    }
}

/// Gives back a buffer that wasn't filled.
///
/// # Safety
/// `raw` was just dequeued from `pws`.
unsafe fn return_unused(pws: &pw::stream::StreamRc, raw: *mut pw::sys::pw_buffer) {
    unsafe {
        finish_buffer(raw, 0, 0, false, 0);
        pws.queue_raw_buffer(raw);
    }
}

// Wayland events.

impl Dispatch<WlRegistry, GlobalListContents> for Cap {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

wayland_client::delegate_noop!(Cap: ignore WlShm);
wayland_client::delegate_noop!(Cap: ignore WlShmPool);
wayland_client::delegate_noop!(Cap: ignore WlBuffer);
wayland_client::delegate_noop!(Cap: ignore ZwpLinuxDmabufV1);
wayland_client::delegate_noop!(Cap: ignore ZwpLinuxBufferParamsV1);
wayland_client::delegate_noop!(Cap: TransomCaptureV1);
wayland_client::delegate_noop!(Cap: ExtImageCaptureSourceV1);
wayland_client::delegate_noop!(Cap: ExtImageCopyCaptureManagerV1);

impl Dispatch<TransomCapturePickV1, u64> for Cap {
    fn event(cap: &mut Self, _: &TransomCapturePickV1, event: transom_capture_pick_v1::Event, id: &u64, _: &Connection, _: &QueueHandle<Self>) {
        use transom_capture_pick_v1::Event;
        let Some(job) = cap.picks.get_mut(id) else { return };
        let answer = match event {
            Event::Source { token, kind, name, x, y, width, height } => {
                job.sources.push(Chosen { token, kind, name, rect: (x, y, width, height) });
                return;
            }
            Event::Color { red, green, blue } => {
                job.color = Some((red, green, blue));
                return;
            }
            Event::Done => match job.color {
                Some((r, g, b)) => PickAnswer::Color(r, g, b),
                None => PickAnswer::Sources(std::mem::take(&mut job.sources)),
            },
            Event::Cancelled => PickAnswer::Cancelled,
            _ => return,
        };
        let job = cap.picks.remove(id).unwrap();
        job.obj.destroy();
        let _ = job.reply.send_blocking(answer);
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, u64> for Cap {
    fn event(cap: &mut Self, _: &ExtImageCopyCaptureSessionV1, event: ext_image_copy_capture_session_v1::Event, id: &u64, _: &Connection, qh: &QueueHandle<Self>) {
        use ext_image_copy_capture_session_v1::Event;
        let pending: Option<&mut Constraints> = if id & SHOT_BIT != 0 { cap.shots.get_mut(id).map(|j| &mut j.pending) } else { cap.streams.iter_mut().find(|s| s.id == *id).map(|s| &mut s.pending) };
        match event {
            Event::BufferSize { width, height } => {
                if let Some(p) = pending {
                    p.width = width;
                    p.height = height;
                    p.shm.clear();
                    p.dmabuf.clear();
                }
            }
            Event::ShmFormat { format } => {
                if let (Some(p), WEnum::Value(f)) = (pending, format) {
                    p.shm.push(formats::shm_to_drm(f as u32));
                }
            }
            Event::DmabufDevice { device } => {
                if let (Some(p), Ok(b)) = (pending, <[u8; 8]>::try_from(device.as_slice())) {
                    p.dmabuf_dev = Some(u64::from_ne_bytes(b));
                }
            }
            Event::DmabufFormat { format, modifiers } => {
                if let Some(p) = pending {
                    let mods = modifiers.chunks_exact(8).map(|c| u64::from_ne_bytes(c.try_into().unwrap())).collect();
                    p.dmabuf.push((format, mods));
                }
            }
            Event::Done => {
                if id & SHOT_BIT != 0 {
                    cap.shot_constraints(*id, qh);
                } else {
                    cap.constraints_done(*id, qh);
                }
            }
            Event::Stopped => {
                if id & SHOT_BIT != 0 {
                    if let Some(j) = cap.shots.remove(id) {
                        j.session.destroy();
                        let _ = j.reply.send_blocking(Err("the screenshot was stopped".into()));
                    }
                } else {
                    cap.end_stream(*id, true);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, u64> for Cap {
    fn event(cap: &mut Self, _: &ExtImageCopyCaptureFrameV1, event: ext_image_copy_capture_frame_v1::Event, id: &u64, _: &Connection, _: &QueueHandle<Self>) {
        use ext_image_copy_capture_frame_v1::{Event, FailureReason};
        match event {
            Event::Ready => {
                if id & SHOT_BIT != 0 {
                    cap.shot_ready(*id);
                } else {
                    cap.frame_done(*id, true, false);
                }
            }
            Event::Failed { reason } => {
                let stopped = matches!(reason, WEnum::Value(FailureReason::Stopped));
                if id & SHOT_BIT != 0 {
                    if let Some(j) = cap.shots.remove(id) {
                        if let Some(f) = j.frame {
                            f.destroy();
                        }
                        j.session.destroy();
                        let _ = j.reply.send_blocking(Err("the screenshot failed".into()));
                    }
                } else {
                    // Buffer constraints: new ones follow (a new size), and
                    // the stream renegotiates; the frame is given back.
                    cap.frame_done(*id, false, stopped);
                }
            }
            _ => {}
        }
    }
}

impl Cap {
    fn shot_constraints(&mut self, id: u64, qh: &QueueHandle<Cap>) {
        let Some(j) = self.shots.get_mut(&id) else { return };
        if j.memfd.is_some() {
            return;
        }
        let c = j.pending.clone();
        // XRGB8888 when offered, else the first format.
        let Some(&drm) = c.shm.iter().find(|f| **f == formats::DRM_XRGB8888).or(c.shm.first()) else {
            let _ = j.reply.send_blocking(Err("no shm format".into()));
            return;
        };
        let shm_code = match drm {
            formats::DRM_ARGB8888 => formats::SHM_ARGB8888,
            formats::DRM_XRGB8888 => formats::SHM_XRGB8888,
            other => other,
        };
        let stride = c.width * 4;
        let Some(fd) = memfd((stride * c.height) as usize) else { return };
        let pool = self.shm.create_pool(fd.as_fd(), (stride * c.height) as i32, qh, ());
        let wl = pool.create_buffer(0, c.width as i32, c.height as i32, stride as i32, wl_shm::Format::try_from(shm_code).unwrap_or(wl_shm::Format::Xrgb8888), qh, ());
        pool.destroy();
        let frame = j.session.create_frame(qh, id);
        frame.attach_buffer(&wl);
        frame.damage_buffer(0, 0, c.width as i32, c.height as i32);
        frame.capture();
        j.memfd = Some((fd, wl, c.width, c.height, stride, drm));
        j.frame = Some(frame);
    }

    fn shot_ready(&mut self, id: u64) {
        let Some(j) = self.shots.remove(&id) else { return };
        if let Some(f) = &j.frame {
            f.destroy();
        }
        j.session.destroy();
        let Some((fd, wl, w, h, stride, drm)) = j.memfd else { return };
        wl.destroy();
        let mut f = std::fs::File::from(fd);
        let mut data = Vec::new();
        use std::io::Seek;
        let _ = f.seek(std::io::SeekFrom::Start(0));
        if f.read_to_end(&mut data).is_err() || data.len() < (stride * h) as usize {
            let _ = j.reply.send_blocking(Err("couldn't read the screenshot".into()));
            return;
        }
        let rgba = to_rgba(&data, w, h, stride, drm);
        let _ = j.reply.send_blocking(Ok(Shot { width: w, height: h, rgba }));
    }
}

/// RGBA bytes from a shm picture of DRM format `drm`.
pub fn to_rgba(data: &[u8], w: u32, h: u32, stride: u32, drm: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        let row = &data[y * stride as usize..y * stride as usize + w as usize * 4];
        for px in row.chunks_exact(4) {
            match drm {
                formats::DRM_ARGB8888 | formats::DRM_XRGB8888 => out.extend_from_slice(&[px[2], px[1], px[0], 255]),
                _ => out.extend_from_slice(&[px[0], px[1], px[2], 255]),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn shm_pictures_to_rgba() {
        // two pixels, BGRx in memory, a stride with padding
        let data = [1u8, 2, 3, 0, 4, 5, 6, 0, 9, 9];
        assert_eq!(super::to_rgba(&data, 2, 1, 10, super::formats::DRM_XRGB8888), vec![3, 2, 1, 255, 6, 5, 4, 255]);
        assert_eq!(super::to_rgba(&data, 1, 1, 10, super::formats::DRM_XBGR8888), vec![1, 2, 3, 255]);
    }

    #[test]
    fn memfds_have_their_size() {
        use std::os::fd::AsRawFd;
        let fd = super::memfd(4096).unwrap();
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        unsafe { libc::fstat(fd.as_raw_fd(), &mut st) };
        assert_eq!(st.st_size, 4096);
    }
}
