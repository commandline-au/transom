//! Screen capture: screen sharing and screenshots (docs/screen-sharing.md).
//!
//! The compositor is the only place pixels leave the screen, and it hands
//! them out only for what the person chose on its own picker (or a
//! screenshot key they pressed):
//!
//! - **Grants.** transom-portal (Transom's xdg-desktop-portal backend) asks
//!   for the picker through `transom_capture_v1.pick`. What the person
//!   chooses comes back as tokens; `create_source` turns a token into an
//!   `ext_image_capture_source_v1`. There is no other way to make a source:
//!   the ext output and toplevel source managers aren't offered.
//! - **Frames** go through the standard ext-image-copy-capture-v1 protocol
//!   into buffers the portal allocates (dmabuf where the GPU can, shm
//!   otherwise), rendered after each repaint of the screen the source is on
//!   when something changed there (render.rs). The PipeWire stream is the
//!   portal's: no PipeWire code runs in the compositor.
//! - **Sharing** is a screencast source alive. The shell is told
//!   (`transom_sharing_v1`) and shows it on the taskbar with Stop; the
//!   compositor draws a border round what is shared (never in the
//!   pictures). Stop ends it here, whatever the app or the portal does.
//! - **Never captured:** the lock and sign-in screens and the secure prompt
//!   (captures turn black while they show), the picker and the snip view.
//!
//! The protocol objects own nothing heavy: a frame holds the client's
//! buffer only until it is filled or fails, sessions and sources are
//! dropped with their objects (and with the client), so a capture left
//! running for hours holds no growing state (the desktop soak's capture
//! load checks this).

pub mod geometry;
pub mod picker;
pub mod render;
pub mod snip;

use std::sync::{Arc, Mutex};

use smithay::desktop::space::SpaceElement;
use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::ext::{
            image_capture_source::v1::server::ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1},
            image_copy_capture::v1::server::{
                ext_image_copy_capture_cursor_session_v1::{self, ExtImageCopyCaptureCursorSessionV1},
                ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
                ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1},
                ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
            },
        },
        wayland_server::{
            backend::ClientId,
            protocol::{wl_buffer::WlBuffer, wl_shm},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
        },
    },
    utils::IsAlive,
};
use transom_protocols::server::capture::{
    transom_capture_pick_v1::{self, TransomCapturePickV1},
    transom_capture_v1::{self, TransomCaptureV1},
    transom_sharing_v1::{self, TransomSharingV1},
};

use crate::shell::WindowElement;
use crate::state::{AnvilState, Backend, ClientState};
use geometry::Picture;

pub const PURPOSE_SCREENCAST: u32 = 0;
pub const PURPOSE_SCREENSHOT: u32 = 1;
pub const PURPOSE_PICK_COLOR: u32 = 2;
pub const KIND_SCREEN: u32 = 1;
pub const KIND_WINDOW: u32 = 2;
pub const KIND_REGION: u32 = 4;

/// What a grant or source shows.
#[derive(Debug, Clone)]
pub enum Target {
    Output(Output),
    Window(WindowElement),
    /// A screenshot already taken (the snip view's choice for the portal).
    Picture(Arc<Picture>),
}

impl Target {
    fn alive(&self) -> bool {
        match self {
            Target::Output(_) | Target::Picture(_) => true,
            Target::Window(w) => w.alive(),
        }
    }
}

/// A choice on the picker not yet made into a source.
#[derive(Debug)]
struct Grant {
    token: u32,
    client: ClientId,
    purpose: u32,
    target: Target,
    app: String,
    name: String,
}

/// A source made from a grant.
#[derive(Debug)]
pub struct Live {
    pub id: u32,
    pub purpose: u32,
    pub target: Target,
    pub app: String,
    pub what: String,
    pub stopped: bool,
}

/// User data of an `ext_image_capture_source_v1`.
pub struct SourceData {
    pub id: u32,
}

/// User data of a session object.
pub struct SessionData {
    pub id: u32,
}

/// User data of a frame object.
pub struct FrameData {
    session: u32,
    inner: Mutex<FrameInner>,
}

#[derive(Default)]
struct FrameInner {
    buffer: Option<WlBuffer>,
    captured: bool,
}

impl FrameData {
    pub fn buffer(&self) -> Option<WlBuffer> {
        self.inner.lock().unwrap().buffer.clone()
    }
}

/// One capture session (the portal has one per stream).
pub struct Session {
    pub id: u32,
    pub resource: ExtImageCopyCaptureSessionV1,
    pub source: u32,
    pub cursors: bool,
    /// The buffer size last announced (physical pixels).
    pub size: (u32, u32),
    /// The frame waiting to be filled (captured, not yet ready or failed).
    pub frame: Option<ExtImageCopyCaptureFrameV1>,
    /// A frame was delivered: later ones wait for something to change.
    pub delivered: bool,
    /// Damage since the last delivered frame (render.rs).
    pub damage: Option<smithay::backend::renderer::damage::OutputDamageTracker>,
    pub stopped: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("id", &self.id).field("source", &self.source).field("size", &self.size).finish()
    }
}

/// A pick waiting for the picker (one shows at a time).
#[derive(Debug)]
pub struct PendingPick {
    pub resource: TransomCapturePickV1,
    pub client: ClientId,
    pub app: String,
    pub purpose: u32,
    pub kinds: u32,
}

/// User data of a pick object.
pub struct PickData;

/// Where dmabuf captures can go: the render GPU and the formats it can
/// render into (DRM fourcc, modifiers).
#[derive(Debug, Clone, Default)]
pub struct DmabufTarget {
    pub dev: u64,
    pub formats: Vec<(u32, Vec<u64>)>,
}

#[derive(Debug, Default)]
pub struct CaptureState {
    next: u32,
    grants: Vec<Grant>,
    pub live: Vec<Live>,
    pub sessions: Vec<Session>,
    sharing: Vec<TransomSharingV1>,
    pub picks: Vec<PendingPick>,
    pub dmabuf: Option<DmabufTarget>,
    /// A screenshot being taken (snip.rs).
    pub freeze: Option<snip::Freeze>,
    /// A delayed snip counting down (snip.rs).
    pub countdown: Option<snip::Countdown>,
    pub settings: snip::Settings,
    /// The sharing picker, while it shows (picker.rs).
    pub picker: Option<picker::Picker>,
    /// The snip view, while it shows (snip.rs).
    pub snip: Option<snip::Snip>,
}

impl CaptureState {
    fn next_id(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1).max(1);
        self.next
    }

    /// A grant for a choice on the picker; returns its token.
    pub fn grant(&mut self, client: ClientId, purpose: u32, target: Target, app: &str, name: &str) -> u32 {
        let token = self.next_id();
        // Grants not made into sources are few (the portal makes each at
        // once); a client that never does keeps at most the last eight (a
        // screenshot's grant holds its picture).
        let mine: Vec<u32> = self.grants.iter().filter(|g| g.client == client).map(|g| g.token).collect();
        if mine.len() >= 8 {
            self.grants.retain(|g| g.token != mine[0]);
        }
        self.grants.push(Grant { token, client, purpose, target, app: app.to_string(), name: name.to_string() });
        token
    }

    /// Whether anything is being shared (for the border and tests).
    pub fn sharing_now(&self) -> impl Iterator<Item = &Live> {
        self.live.iter().filter(|l| l.purpose == PURPOSE_SCREENCAST && !l.stopped)
    }

    /// The live source for a session.
    pub fn live_of(&self, s: &Session) -> Option<&Live> {
        self.live.iter().find(|l| l.id == s.source)
    }

    /// Fails a session's waiting frame (it keeps the session).
    pub fn fail_frame(&mut self, session: u32, reason: ext_image_copy_capture_frame_v1::FailureReason) {
        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == session) {
            if let Some(f) = s.frame.take() {
                f.failed(reason);
            }
        }
    }

    /// Stops a source: its sessions are told, its frames fail, the taskbar
    /// forgets it. The objects stay until the client destroys them.
    pub fn stop(&mut self, id: u32) {
        let Some(l) = self.live.iter_mut().find(|l| l.id == id && !l.stopped) else { return };
        l.stopped = true;
        let screencast = l.purpose == PURPOSE_SCREENCAST;
        tracing::info!(id, app = l.app, what = l.what, "capture stopped");
        for s in self.sessions.iter_mut().filter(|s| s.source == id && !s.stopped) {
            s.stopped = true;
            if let Some(f) = s.frame.take() {
                f.failed(ext_image_copy_capture_frame_v1::FailureReason::Stopped);
            }
            s.resource.stopped();
            s.damage = None;
        }
        if screencast {
            for sh in &self.sharing {
                sh.stopped(id);
            }
        }
    }

    /// Stops sources whose window closed or whose screen went away.
    pub fn stop_gone(&mut self, outputs: &[Output]) {
        let gone: Vec<u32> = self
            .live
            .iter()
            .filter(|l| !l.stopped)
            .filter(|l| match &l.target {
                Target::Output(o) => !outputs.contains(o),
                t => !t.alive(),
            })
            .map(|l| l.id)
            .collect();
        for id in gone {
            self.stop(id);
        }
    }

    /// A client went away: its grants go too (its objects are destroyed by
    /// the server, which calls `destroyed` below for each).
    fn forget_client(&mut self, client: &ClientId) {
        self.grants.retain(|g| &g.client != client);
        self.picks.retain(|p| &p.client != client);
    }
}

/// The program on the other end of a new connection is transom-portal.
pub fn is_portal_stream(stream: &std::os::unix::net::UnixStream) -> bool {
    crate::foreign::stream_program_is(stream, "transom-portal")
}

fn client_is_portal(client: &Client) -> bool {
    client.get_data::<ClientState>().is_some_and(|c| c.is_portal)
}

fn client_is_shell(client: &Client) -> bool {
    client.get_data::<ClientState>().is_some_and(|c| c.is_shell)
}

pub fn init<B: Backend + 'static>(dh: &DisplayHandle) {
    dh.create_global::<AnvilState<B>, TransomCaptureV1, _>(1, ());
    dh.create_global::<AnvilState<B>, TransomSharingV1, _>(1, ());
    dh.create_global::<AnvilState<B>, ExtImageCopyCaptureManagerV1, _>(1, ());
}

/// An enum argument's number, known to this version or not.
fn raw<T: Into<u32>>(w: WEnum<T>) -> u32 {
    match w {
        WEnum::Value(v) => v.into(),
        WEnum::Unknown(u) => u,
    }
}

fn monotonic_now() -> (u64, u32) {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec as u64, ts.tv_nsec as u32)
}

/// Sends a frame's last events after its buffer was filled.
pub fn frame_ready(frame: &ExtImageCopyCaptureFrameV1, damage: &[geometry::Rect]) {
    use smithay::reexports::wayland_server::protocol::wl_output;
    frame.transform(wl_output::Transform::Normal);
    for d in damage {
        frame.damage(d.x, d.y, d.w, d.h);
    }
    let (sec, nsec) = monotonic_now();
    frame.presentation_time((sec >> 32) as u32, sec as u32, nsec);
    frame.ready();
}

impl<B: Backend + 'static> AnvilState<B> {
    /// The size of a target's pictures in physical pixels.
    pub fn target_size(&self, t: &Target) -> Option<(u32, u32)> {
        match t {
            Target::Output(o) => {
                let mode = o.current_mode()?;
                let s = o.current_transform().transform_size(mode.size);
                Some((s.w.max(1) as u32, s.h.max(1) as u32))
            }
            Target::Window(w) => {
                // The window's outline (its title bar and all), not its
                // bounding box: that has the resize band round a
                // decorated window and a program's own shadows round an
                // undecorated one, which the picture would show as a
                // black frame.
                let g = w.geometry();
                let scale = self.space.outputs_for_element(w).first().map(|o| o.current_scale().fractional_scale()).unwrap_or(1.0);
                Some(geometry::window_buffer_size(g.size.w, g.size.h, scale))
            }
            Target::Picture(p) => Some((p.width, p.height)),
        }
    }

    /// Tells a session what buffers it may send.
    fn send_constraints(&self, s: &ExtImageCopyCaptureSessionV1, target: &Target, size: (u32, u32)) {
        s.buffer_size(size.0, size.1);
        for f in geometry::SHM_FORMATS {
            if let Ok(f) = wl_shm::Format::try_from(f) {
                s.shm_format(f);
            }
        }
        // A picture in memory is copied by the processor: shm only.
        if !matches!(target, Target::Picture(_)) {
            if let Some(d) = &self.capture.dmabuf {
                s.dmabuf_device(d.dev.to_ne_bytes().to_vec());
                for (fourcc, mods) in &d.formats {
                    s.dmabuf_format(*fourcc, mods.iter().flat_map(|m| m.to_ne_bytes()).collect());
                }
            }
        }
        s.done();
    }

    /// Checks sessions after something changed (a screen's mode, a window's
    /// size): new sizes are announced, frames for the old size fail.
    pub fn capture_refresh(&mut self) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        self.capture.stop_gone(&outputs);
        let mut changed = Vec::new();
        for s in self.capture.sessions.iter().filter(|s| !s.stopped) {
            let Some(l) = self.capture.live_of(s) else { continue };
            if let Some(size) = self.target_size(&l.target) {
                if size != s.size {
                    changed.push((s.id, size, l.target.clone()));
                }
            }
        }
        for (id, size, target) in changed {
            tracing::info!(id, ?size, "capture size changed");
            self.capture.fail_frame(id, ext_image_copy_capture_frame_v1::FailureReason::BufferConstraints);
            if let Some(s) = self.capture.sessions.iter_mut().find(|s| s.id == id) {
                s.size = size;
                s.damage = None;
                s.delivered = false;
            }
            if let Some(s) = self.capture.sessions.iter().find(|s| s.id == id) {
                self.send_constraints(&s.resource, &target, size);
            }
        }
    }

    /// Fills frames of picture sources at once (no rendering involved).
    fn capture_pictures(&mut self) {
        let mut done = Vec::new();
        for s in self.capture.sessions.iter().filter(|s| s.frame.is_some() && !s.stopped) {
            let Some(Live { target: Target::Picture(p), .. }) = self.capture.live_of(s) else { continue };
            let frame = s.frame.as_ref().unwrap();
            let ok = frame.data::<FrameData>().and_then(|d| d.buffer()).is_some_and(|b| render::copy_picture_to_shm(p, &b));
            done.push((s.id, ok, p.width as i32, p.height as i32));
        }
        for (id, ok, w, h) in done {
            if !ok {
                self.capture.fail_frame(id, ext_image_copy_capture_frame_v1::FailureReason::BufferConstraints);
                continue;
            }
            if let Some(s) = self.capture.sessions.iter_mut().find(|s| s.id == id) {
                if let Some(f) = s.frame.take() {
                    frame_ready(&f, &[geometry::Rect::new(0, 0, w, h)]);
                    s.delivered = true;
                }
            }
        }
    }

    /// Whether captures must show black now: the lock or sign-in screen or
    /// the secure prompt is up.
    pub fn capture_blacked_out(&self) -> bool {
        self.screen.is_some() || self.prompt.is_some()
    }

    /// The border round each shared screen or window (Windows draws a
    /// yellow one), in desktop coordinates: drawn on screen, never in the
    /// pictures. Each is (what is shared, whether it is a screen, the
    /// screen it belongs to): see `geometry::border_strips`.
    pub fn sharing_borders(&self) -> Vec<(geometry::Rect, bool, geometry::Rect)> {
        let rect = |r: smithay::utils::Rectangle<i32, smithay::utils::Logical>| geometry::Rect::new(r.loc.x, r.loc.y, r.size.w, r.size.h);
        let mut v = Vec::new();
        for l in self.capture.sharing_now() {
            match &l.target {
                Target::Output(o) => v.extend(self.space.output_geometry(o).map(|g| (rect(g), true, rect(g)))),
                Target::Window(w) => {
                    let home = self.space.outputs_for_element(w).first().and_then(|o| self.space.output_geometry(o));
                    if let (Some(loc), Some(home)) = (self.space.element_location(w), home) {
                        let mut g = w.geometry();
                        g.loc += loc;
                        v.push((rect(g), false, rect(home)));
                    }
                }
                Target::Picture(_) => {}
            }
        }
        v
    }

    /// The shell asked to stop sharing `id`.
    pub fn stop_sharing(&mut self, id: u32) {
        self.capture.stop(id);
        self.redraw();
    }
}

// transom_capture_v1: the portal's grants.

impl<B: Backend + 'static> GlobalDispatch<TransomCaptureV1, ()> for AnvilState<B> {
    fn bind(_state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<TransomCaptureV1>, _: &(), init: &mut DataInit<'_, Self>) {
        init.init(resource, ());
    }
    fn can_view(client: Client, _: &()) -> bool {
        client_is_portal(&client)
    }
}

impl<B: Backend + 'static> Dispatch<TransomCaptureV1, ()> for AnvilState<B> {
    fn request(state: &mut Self, client: &Client, res: &TransomCaptureV1, request: transom_capture_v1::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        use transom_capture_v1::Request;
        match request {
            Request::Pick { pick, app, purpose, kinds, flags: _ } => {
                let resource = init.init(pick, PickData);
                let (purpose, kinds) = (raw(purpose), raw(kinds));
                tracing::info!(app, purpose, kinds, "capture picker asked for");
                state.capture.picks.push(PendingPick { resource, client: client.id(), app, purpose, kinds });
                state.next_pick();
            }
            Request::CreateSource { source, token } => {
                let Some(i) = state.capture.grants.iter().position(|g| g.token == token && g.client == client.id()) else {
                    res.post_error(transom_capture_v1::Error::UnknownToken, format!("no grant {token} for this client"));
                    return;
                };
                let g = state.capture.grants.remove(i);
                let id = state.capture.next_id();
                init.init(source, SourceData { id });
                if g.purpose == PURPOSE_SCREENCAST {
                    for sh in &state.capture.sharing {
                        sh.started(id, g.app.clone(), g.name.clone());
                    }
                    tracing::info!(id, app = g.app, what = g.name, "sharing started");
                    state.redraw();
                }
                state.capture.live.push(Live { id, purpose: g.purpose, target: g.target, app: g.app, what: g.name, stopped: false });
            }
            Request::Destroy => {}
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, client: ClientId, _: &TransomCaptureV1, _: &()) {
        state.capture.forget_client(&client);
    }
}

impl<B: Backend + 'static> Dispatch<TransomCapturePickV1, PickData> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, res: &TransomCapturePickV1, request: transom_capture_pick_v1::Request, _: &PickData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        if let transom_capture_pick_v1::Request::Destroy = request {
            state.forget_pick(res);
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, res: &TransomCapturePickV1, _: &PickData) {
        state.forget_pick(res);
    }
}

impl<B: Backend + 'static> GlobalDispatch<TransomSharingV1, ()> for AnvilState<B> {
    fn bind(state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<TransomSharingV1>, _: &(), init: &mut DataInit<'_, Self>) {
        let s = init.init(resource, ());
        // A shell started (or restarted) while something is shared hears of it.
        for l in state.capture.sharing_now() {
            s.started(l.id, l.app.clone(), l.what.clone());
        }
        state.capture.sharing.push(s);
    }
    fn can_view(client: Client, _: &()) -> bool {
        client_is_shell(&client)
    }
}

impl<B: Backend + 'static> Dispatch<TransomSharingV1, ()> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, res: &TransomSharingV1, request: transom_sharing_v1::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        match request {
            transom_sharing_v1::Request::Stop { id } => state.stop_sharing(id),
            transom_sharing_v1::Request::Destroy => state.capture.sharing.retain(|s| s != res),
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, res: &TransomSharingV1, _: &()) {
        state.capture.sharing.retain(|s| s != res);
    }
}

// ext_image_capture_source_v1: only made by create_source above.

impl<B: Backend + 'static> Dispatch<ExtImageCaptureSourceV1, SourceData> for AnvilState<B> {
    fn request(_state: &mut Self, _: &Client, _: &ExtImageCaptureSourceV1, _request: ext_image_capture_source_v1::Request, _: &SourceData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
    fn destroyed(state: &mut Self, _: ClientId, _: &ExtImageCaptureSourceV1, data: &SourceData) {
        // Sessions made from it keep running until destroyed (the protocol
        // allows destroying the source after create_session), but the
        // sharing ends for the taskbar only when they are gone too.
        let id = data.id;
        if !state.capture.sessions.iter().any(|s| s.source == id) {
            state.capture.stop(id);
            state.capture.live.retain(|l| l.id != id);
            state.redraw();
        }
    }
}

// ext-image-copy-capture-v1.

impl<B: Backend + 'static> GlobalDispatch<ExtImageCopyCaptureManagerV1, ()> for AnvilState<B> {
    fn bind(_state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<ExtImageCopyCaptureManagerV1>, _: &(), init: &mut DataInit<'_, Self>) {
        init.init(resource, ());
    }
    fn can_view(client: Client, _: &()) -> bool {
        client_is_portal(&client)
    }
}

impl<B: Backend + 'static> Dispatch<ExtImageCopyCaptureManagerV1, ()> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, res: &ExtImageCopyCaptureManagerV1, request: ext_image_copy_capture_manager_v1::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        use ext_image_copy_capture_manager_v1::{Options, Request};
        match request {
            Request::CreateSession { session, source, options } => {
                let opts = match options {
                    WEnum::Value(o) => o,
                    WEnum::Unknown(_) => {
                        res.post_error(ext_image_copy_capture_manager_v1::Error::InvalidOption, "unknown option");
                        return;
                    }
                };
                let id = state.capture.next_id();
                let s = init.init(session, SessionData { id });
                let src = source.data::<SourceData>().map(|d| d.id);
                let live = src.and_then(|src| state.capture.live.iter().find(|l| l.id == src && !l.stopped));
                let Some(live) = live else {
                    // An unknown or stopped source: a session that has already ended.
                    s.stopped();
                    return;
                };
                let (source_id, target) = (live.id, live.target.clone());
                let Some(size) = state.target_size(&target) else {
                    s.stopped();
                    return;
                };
                state.send_constraints(&s, &target, size);
                state.capture.sessions.push(Session { id, resource: s, source: source_id, cursors: opts.contains(Options::PaintCursors), size, frame: None, delivered: false, damage: None, stopped: false });
            }
            Request::CreatePointerCursorSession { session, .. } => {
                // Cursors as metadata aren't offered yet (the portal
                // advertises embedded and hidden only): a cursor session
                // that never enters.
                init.init(session, ());
            }
            Request::Destroy => {}
            _ => {}
        }
    }
}

impl<B: Backend + 'static> Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for AnvilState<B> {
    fn request(_state: &mut Self, _: &Client, _: &ExtImageCopyCaptureCursorSessionV1, request: ext_image_copy_capture_cursor_session_v1::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        if let ext_image_copy_capture_cursor_session_v1::Request::GetCaptureSession { session } = request {
            let s = init.init(session, SessionData { id: 0 });
            s.stopped();
        }
    }
}

impl<B: Backend + 'static> Dispatch<ExtImageCopyCaptureSessionV1, SessionData> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, res: &ExtImageCopyCaptureSessionV1, request: ext_image_copy_capture_session_v1::Request, data: &SessionData, _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        use ext_image_copy_capture_session_v1::Request;
        match request {
            Request::CreateFrame { frame } => {
                let f = init.init(frame, FrameData { session: data.id, inner: Mutex::new(FrameInner::default()) });
                let Some(s) = state.capture.sessions.iter().find(|s| s.id == data.id) else {
                    f.failed(ext_image_copy_capture_frame_v1::FailureReason::Stopped);
                    return;
                };
                if s.frame.as_ref().is_some_and(|x| x.is_alive()) {
                    res.post_error(ext_image_copy_capture_session_v1::Error::DuplicateFrame, "a frame is already waiting");
                }
            }
            Request::Destroy => state.end_session(data.id),
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, _: &ExtImageCopyCaptureSessionV1, data: &SessionData) {
        state.end_session(data.id);
    }
}

impl<B: Backend + 'static> Dispatch<ExtImageCopyCaptureFrameV1, FrameData> for AnvilState<B> {
    fn request(state: &mut Self, _: &Client, res: &ExtImageCopyCaptureFrameV1, request: ext_image_copy_capture_frame_v1::Request, data: &FrameData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        use ext_image_copy_capture_frame_v1::{Error, FailureReason, Request};
        match request {
            Request::AttachBuffer { buffer } => {
                let mut i = data.inner.lock().unwrap();
                if i.captured {
                    res.post_error(Error::AlreadyCaptured, "attach_buffer after capture");
                    return;
                }
                i.buffer = Some(buffer);
            }
            Request::DamageBuffer { x, y, width, height } => {
                // Transom fills the whole buffer each time (render.rs), so
                // the client's damage is only checked.
                if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    res.post_error(Error::InvalidBufferDamage, "invalid damage");
                } else if data.inner.lock().unwrap().captured {
                    res.post_error(Error::AlreadyCaptured, "damage_buffer after capture");
                }
            }
            Request::Capture => {
                {
                    let mut i = data.inner.lock().unwrap();
                    if i.captured {
                        res.post_error(Error::AlreadyCaptured, "capture sent twice");
                        return;
                    }
                    if i.buffer.is_none() {
                        res.post_error(Error::NoBuffer, "capture without a buffer");
                        return;
                    }
                    i.captured = true;
                }
                let Some(s) = state.capture.sessions.iter_mut().find(|s| s.id == data.session) else {
                    res.failed(FailureReason::Stopped);
                    return;
                };
                if s.stopped {
                    res.failed(FailureReason::Stopped);
                    return;
                }
                if let Some(old) = s.frame.replace(res.clone()) {
                    old.failed(FailureReason::Unknown);
                }
                // Pictures are filled now; screens and windows at the next
                // repaint (at once for a first frame: render.rs).
                state.capture_pictures();
                state.redraw();
            }
            Request::Destroy => {
                // The buffer goes with the frame.
                data.inner.lock().unwrap().buffer = None;
                if let Some(s) = state.capture.sessions.iter_mut().find(|s| s.id == data.session) {
                    if s.frame.as_ref() == Some(res) {
                        s.frame = None;
                    }
                }
            }
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, res: &ExtImageCopyCaptureFrameV1, data: &FrameData) {
        data.inner.lock().unwrap().buffer = None;
        if let Some(s) = state.capture.sessions.iter_mut().find(|s| s.id == data.session) {
            if s.frame.as_ref() == Some(res) {
                s.frame = None;
            }
        }
    }
}

impl<B: Backend + 'static> AnvilState<B> {
    /// A session went. A share lasts while a session on its source does:
    /// with the last one gone it ends (the portal makes one session per
    /// source, so a source isn't reused after its session ends).
    fn end_session(&mut self, id: u32) {
        let Some(i) = self.capture.sessions.iter().position(|s| s.id == id) else { return };
        let src = self.capture.sessions.remove(i).source;
        if !self.capture.sessions.iter().any(|s| s.source == src) {
            self.capture.stop(src);
            self.capture.live.retain(|l| l.id != src);
            self.redraw();
        }
    }
}
