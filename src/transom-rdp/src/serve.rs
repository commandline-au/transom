//! `transom-rdp serve`: the remote desktop server (roadmap step 12;
//! docs/remote.md). Windows' Remote Desktop Connection (or any RDP client)
//! connects over TLS. A name and password it brings are checked by
//! transom-authd as a sign-in at the computer would be; without them (as
//! Windows' client connects unless they are saved) or when they are wrong,
//! it shows a sign-in screen (transom-login --remote-greeter). Then that
//! person's remote session (transom-login --remote: a desktop drawn in
//! memory by transom-compositor --remote) is started, or found if it is
//! running and fitted to the client's size, and its picture and input go
//! back and forth. One person at a time; the session stays when the
//! connection ends, until they sign out. Connecting again takes over from a
//! connection still open (a laptop that slept, another computer).

use anyhow::{anyhow, bail, Context};
use core::num::{NonZeroU16, NonZeroUsize};
use ironrdp_server::{
    BitmapUpdate, CredentialDecision, CredentialValidationError, CredentialValidator, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent, MouseEvent,
    PixelFormat, RdpServer, RdpServerDisplay, RdpServerDisplayUpdates, RdpServerInputHandler, ServerEvent, TlsIdentityCtx,
};
use std::collections::VecDeque;
use std::io::{BufRead as _, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::oneshot;

/// Where the TLS certificate lives (made at the first start).
const CERT_DIR: &str = "/config/remote-desktop";
const DEFAULT_SIZE: (u16, u16) = (1280, 800);
pub const PORT: u16 = 3389;
const LOGIN: &str = "/usr/lib/transom/transom-login";

/// Connections nobody has signed in on yet: how many at once, how long one
/// may take to get as far as its picture, and to sign in.
const WAITING_AT_MOST: usize = 8;
const HANDSHAKE: Duration = Duration::from_secs(60);
const SIGN_IN: Duration = Duration::from_secs(5 * 60);

struct Session {
    name: String,
    uid: u32,
    child: Child,
    width: u16,
    height: u16,
}

impl Session {
    fn dir(&self) -> PathBuf {
        remote_dir(self.uid)
    }
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None)) && self.dir().join("control.sock").exists()
    }
}

fn remote_dir(uid: u32) -> PathBuf {
    PathBuf::from(format!("/run/user/{uid}/remote/transom-remote"))
}

/// A connection that can be ended from outside it.
struct Link {
    id: u64,
    quit: tokio::sync::mpsc::UnboundedSender<ServerEvent>,
    abort: tokio::task::AbortHandle,
}

impl Link {
    /// Ends it: asked first, then cut (one whose client has gone may be
    /// stuck sending).
    fn end(self, why: &str) {
        let _ = self.quit.send(ServerEvent::Quit(why.into()));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            self.abort.abort();
        });
    }
}

/// The sign-in screen, for one connection at a time.
struct Greeter {
    id: u64,
    child: Child,
    dir: PathBuf,
}

impl Greeter {
    /// Ends it and waits: the next one uses the same folder.
    fn stop(mut self) {
        if let Ok(mut s) = UnixStream::connect(self.dir.join("control.sock")) {
            let _ = writeln!(s, "quit");
        }
        let until = Instant::now() + Duration::from_secs(4);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() > until {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[derive(Default)]
struct Shared {
    session: Mutex<Option<Session>>,
    greeter: Mutex<Option<Greeter>>,
    /// The connection showing the session, and the one at the sign-in screen.
    active: Mutex<Option<Link>>,
    signing_in: Mutex<Option<Link>>,
    next: AtomicU64,
    waiting: AtomicUsize,
}

/// Within what the compositor handles well; an even width.
fn fitting((w, h): (u16, u16)) -> (u16, u16) {
    ((w.clamp(640, 3840) / 2) * 2, h.clamp(480, 2160))
}

/// Waits for a compositor just started to take connections.
fn wait_ready(child: &mut Child, dir: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dir.join("control.sock").exists() {
        if Instant::now() > deadline || !matches!(child.try_wait(), Ok(None)) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Asks a running desktop for another size: the size it has then.
fn resize(dir: &Path, size: (u16, u16)) -> anyhow::Result<(u16, u16)> {
    let mut s = UnixStream::connect(dir.join("control.sock")).context("the session's control socket")?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut r = std::io::BufReader::new(s.try_clone()?);
    let mut asked = false;
    let mut now = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).context("waiting for the session's size")? == 0 {
            bail!("the session ended");
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let ["size", w, h] = f.as_slice() else { continue };
        let has = (w.parse().unwrap_or(0), h.parse().unwrap_or(0));
        if has == size || (asked && now.is_some()) {
            return Ok(has);
        }
        now = Some(has);
        asked = true;
        writeln!(s, "size {} {}", size.0, size.1)?;
    }
}

impl Shared {
    /// Whose session is running.
    fn running_user(&self) -> Option<String> {
        let mut s = self.session.lock().unwrap();
        let sess = s.as_mut()?;
        if sess.alive() { Some(sess.name.clone()) } else { None }
    }

    /// This person's session at this size: the running one (fitted to it),
    /// or a new one. Waits for its compositor to be ready.
    fn ensure_session(&self, name: &str, uid: u32, size: (u16, u16)) -> anyhow::Result<((u16, u16), PathBuf)> {
        let mut guard = self.session.lock().unwrap();
        let (w, h) = fitting(size);
        if let Some(s) = guard.as_mut() {
            if s.alive() && s.name == name {
                if (s.width, s.height) != (w, h) {
                    match resize(&s.dir(), (w, h)) {
                        Ok(now) => (s.width, s.height) = now,
                        Err(e) => eprintln!("transom-rdp: the session keeps its size: {e:#}"),
                    }
                    note_session(name, uid, (s.width, s.height));
                }
                return Ok(((s.width, s.height), s.dir()));
            }
            if s.alive() {
                bail!("{} is using the remote desktop", s.name);
            }
        }
        let dir = remote_dir(uid);
        let _ = std::fs::remove_file(dir.join("control.sock"));
        let mut child = Command::new(LOGIN)
            .args(["--remote", name, &format!("{w}x{h}")])
            .stdin(Stdio::null())
            .spawn()
            .context("starting the remote session")?;
        if !wait_ready(&mut child, &dir) {
            bail!("the remote session for {name} didn't start (see /run/user/{uid}/remote/desktop.log)");
        }
        eprintln!("transom-rdp: started the remote session for {name} at {w}x{h}");
        note_session(name, uid, (w, h));
        *guard = Some(Session { name: name.into(), uid, child, width: w, height: h });
        Ok(((w, h), dir))
    }
}

/// For transom remote-desktop (who, and where to look for it running).
fn note_session(name: &str, uid: u32, (w, h): (u16, u16)) {
    let _ = std::fs::create_dir_all("/run/transom/remote-desktop");
    let _ = std::fs::write("/run/transom/remote-desktop/session", format!("{name} {uid} {w}x{h}\n"));
}

/// Who signed in: name and uid.
type Who = (String, u32);

/// One client's connection.
struct Conn {
    shared: Arc<Shared>,
    id: u64,
    link: Mutex<Option<Link>>,
    signed: Mutex<Option<Who>>,
    is_signed: AtomicBool,
    /// It has got as far as its picture.
    showing: AtomicBool,
    /// For the sign-in screen: the name the client gave, and why that
    /// wasn't enough.
    hint: Mutex<(String, String)>,
    outcome: Mutex<Option<oneshot::Receiver<Option<Who>>>>,
    /// The size the client asked for, the one it has been told, and the
    /// picture's.
    client: Mutex<Option<(u16, u16)>>,
    told: Mutex<Option<(u16, u16)>>,
    source: Mutex<Option<(u16, u16)>>,
    /// The compositor's control socket, for input.
    control: Mutex<Option<UnixStream>>,
}

impl Conn {
    fn send(&self, line: &str) {
        let mut c = self.control.lock().unwrap();
        if let Some(s) = c.as_mut() {
            if writeln!(s, "{line}").is_err() {
                *c = None;
            }
        }
    }

    /// This person has signed in here: an earlier connection of theirs ends.
    fn sign_in(&self, who: Who) {
        eprintln!("transom-rdp: {} signed in", who.0);
        *self.signed.lock().unwrap() = Some(who);
        if !self.is_signed.swap(true, Ordering::SeqCst) {
            self.shared.waiting.fetch_sub(1, Ordering::SeqCst);
        }
        self.become_the(&self.shared.active);
    }

    /// Puts this connection in its place, ending the one there.
    fn become_the(&self, place: &Mutex<Option<Link>>) {
        let Some(mine) = self.link.lock().unwrap().take() else { return };
        let again = Link { id: mine.id, quit: mine.quit.clone(), abort: mine.abort.clone() };
        *self.link.lock().unwrap() = Some(again);
        let old = place.lock().unwrap().replace(mine);
        if let Some(old) = old.filter(|o| o.id != self.id) {
            old.end("another connection took its place");
        }
    }

    /// What this connection shows: the person's session, or the sign-in
    /// screen. Its size and folder. (Blocks while it starts.)
    fn ready(&self) -> anyhow::Result<((u16, u16), PathBuf)> {
        let wanted = self.client.lock().unwrap().unwrap_or(DEFAULT_SIZE);
        let signed = self.signed.lock().unwrap().clone();
        let r = match signed {
            Some((name, uid)) => self.shared.ensure_session(&name, uid, wanted)?,
            None => self.greeter(fitting(wanted))?,
        };
        *self.source.lock().unwrap() = Some(r.0);
        Ok(r)
    }

    fn greeter(&self, size: (u16, u16)) -> anyhow::Result<((u16, u16), PathBuf)> {
        let mut guard = self.shared.greeter.lock().unwrap();
        if let Some(g) = guard.as_ref().filter(|g| g.id == self.id) {
            return Ok((size, g.dir.clone()));
        }
        self.become_the(&self.shared.signing_in);
        if let Some(old) = guard.take() {
            old.stop();
        }
        let uid = transom_config::accounts::Accounts::load(Path::new(transom_config::accounts::DEFAULTS), None)
            .ok()
            .and_then(|(a, _)| a.system.iter().find(|a| a.name == "greeter").map(|a| a.uid))
            .ok_or_else(|| anyhow!("there is no 'greeter' account"))?;
        let dir = remote_dir(uid);
        let _ = std::fs::remove_file(dir.join("control.sock"));
        let (name, why) = self.hint.lock().unwrap().clone();
        let mut child = Command::new(LOGIN)
            .args(["--remote-greeter", &format!("{}x{}", size.0, size.1)])
            .env("TRANSOM_SIGNIN_NAME", name)
            .env("TRANSOM_SIGNIN_WHY", why)
            .env("TRANSOM_SIGNIN_ONLY", self.shared.running_user().unwrap_or_default())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .context("starting the sign-in screen")?;
        // Its answer, once someone has signed in (nothing if it just ended).
        let (tx, rx) = oneshot::channel();
        let out = child.stdout.take();
        std::thread::spawn(move || {
            let mut who = None;
            for line in out.into_iter().flat_map(|o| std::io::BufReader::new(o).lines()).map_while(Result::ok) {
                if let Some((name, uid)) = line.strip_prefix("signed ").and_then(|l| l.rsplit_once(' ')) {
                    who = uid.parse().ok().map(|u| (name.to_string(), u));
                }
            }
            let _ = tx.send(who);
        });
        if !wait_ready(&mut child, &dir) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the sign-in screen didn't start (see /run/user/{uid}/remote/desktop.log)");
        }
        *self.outcome.lock().unwrap() = Some(rx);
        *guard = Some(Greeter { id: self.id, child, dir: dir.clone() });
        Ok((size, dir))
    }

    /// The connection has ended: its places are free again.
    fn over(&self) {
        for place in [&self.shared.active, &self.shared.signing_in] {
            let mut p = place.lock().unwrap();
            if p.as_ref().is_some_and(|l| l.id == self.id) {
                *p = None;
            }
        }
        let mut g = self.shared.greeter.lock().unwrap();
        if g.as_ref().is_some_and(|g| g.id == self.id) {
            if let Some(g) = g.take() {
                g.stop();
            }
        }
        drop(g);
        if !self.is_signed.load(Ordering::SeqCst) {
            self.shared.waiting.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Asks transom-authd whether this name and password may sign in.
fn authd_login(name: &str, password: &str) -> Result<Who, String> {
    use transom_config::proto;
    let conn = UnixStream::connect(proto::SOCKET).map_err(|e| format!("the sign-in service: {e}"))?;
    proto::send(&conn, &["login", name, password, "remote"]).map_err(|e| e.to_string())?;
    let mut r = std::io::BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the sign-in service closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") if reply.len() >= 3 => Ok((reply[1].clone(), reply[2].parse().map_err(|_| "bad reply")?)),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "Sign-in failed.".into())),
    }
}

struct Validator(Arc<Conn>);

#[async_trait::async_trait]
impl CredentialValidator for Validator {
    /// Always lets the connection go on: to the person's session, or to the
    /// sign-in screen (which says what was wrong).
    async fn validate(&self, c: &Credentials) -> Result<CredentialDecision, CredentialValidationError> {
        // The name may come as DOMAIN\name or name@domain.
        let name: String = c.username.rsplit('\\').next().unwrap_or("").split('@').next().unwrap_or("").chars().filter(|c| !c.is_control()).take(64).collect();
        let mut why = String::new();
        if !name.is_empty() && !c.password.is_empty() {
            let (n, pw) = (name.clone(), c.password.clone());
            match tokio::task::spawn_blocking(move || authd_login(&n, &pw)).await {
                Ok(Ok(who)) => match self.0.shared.running_user() {
                    Some(other) if other != who.0 => {
                        eprintln!("transom-rdp: {name} has to wait: {other} is using the remote desktop");
                        why = format!("{other} is using the remote desktop. Try again once they have signed out.");
                    }
                    _ => {
                        self.0.sign_in(who);
                        return Ok(CredentialDecision::Accept);
                    }
                },
                Ok(Err(e)) => {
                    eprintln!("transom-rdp: refused {name}: {e}");
                    why = e;
                }
                Err(_) => return Ok(CredentialDecision::Reject),
            }
        }
        *self.0.hint.lock().unwrap() = (name, why);
        Ok(CredentialDecision::Accept)
    }
}

struct Display(Arc<Conn>);

impl Display {
    async fn ready(&self) -> anyhow::Result<((u16, u16), PathBuf)> {
        let conn = self.0.clone();
        tokio::task::spawn_blocking(move || conn.ready()).await?
    }
}

#[async_trait::async_trait]
impl RdpServerDisplay for Display {
    async fn size(&mut self) -> DesktopSize {
        let (width, height) = self.0.source.lock().unwrap().or(*self.0.client.lock().unwrap()).unwrap_or(DEFAULT_SIZE);
        DesktopSize { width, height }
    }

    async fn request_initial_size(&mut self, client: DesktopSize) -> DesktopSize {
        let asked = (client.width, client.height);
        // (It is asked again after a change of size: the first one counts.)
        self.0.client.lock().unwrap().get_or_insert(asked);
        self.0.told.lock().unwrap().get_or_insert(asked);
        match self.ready().await {
            Ok(((width, height), _)) => DesktopSize { width, height },
            Err(e) => {
                eprintln!("transom-rdp: {e:#}");
                client
            }
        }
    }

    async fn updates(&mut self) -> anyhow::Result<Box<dyn RdpServerDisplayUpdates>> {
        let (size, dir) = self.ready().await?;
        self.0.showing.store(true, Ordering::SeqCst);
        let mut u = Updates::open(self.0.clone(), size, &dir)?;
        u.tell_size(size);
        Ok(Box::new(u))
    }
}

/// The session's picture, mapped read-only.
struct Frame {
    ptr: *const u8,
    len: usize,
    width: usize,
    height: usize,
}

unsafe impl Send for Frame {}

impl Frame {
    fn map(path: &Path, width: usize, height: usize) -> anyhow::Result<Frame> {
        use std::os::fd::AsRawFd;
        let f = std::fs::File::open(path).with_context(|| format!("{}", path.display()))?;
        let len = width * height * 4;
        if (f.metadata()?.len() as usize) < len {
            bail!("the session's picture is smaller than its size");
        }
        let p = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, f.as_raw_fd(), 0) };
        if p == libc::MAP_FAILED {
            bail!("mapping the session's picture: {}", std::io::Error::last_os_error());
        }
        Ok(Frame { ptr: p as *const u8, len, width, height })
    }

    /// One rectangle of it as a bitmap (rows copied out).
    fn bitmap(&self, x: usize, y: usize, w: usize, h: usize) -> Option<BitmapUpdate> {
        let (w, h) = (w.min(self.width.saturating_sub(x)), h.min(self.height.saturating_sub(y)));
        if w == 0 || h == 0 {
            return None;
        }
        let all = unsafe { std::slice::from_raw_parts(self.ptr, self.len) };
        let mut data = Vec::with_capacity(w * h * 4);
        for row in y..y + h {
            let start = (row * self.width + x) * 4;
            data.extend_from_slice(&all[start..start + w * 4]);
        }
        Some(BitmapUpdate {
            x: x as u16,
            y: y as u16,
            width: NonZeroU16::new(w as u16)?,
            height: NonZeroU16::new(h as u16)?,
            format: PixelFormat::BgrX32,
            data: data.into(),
            stride: NonZeroUsize::new(w * 4)?,
        })
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.ptr as *mut libc::c_void, self.len) };
    }
}

struct Updates {
    conn: Arc<Conn>,
    reader: BufReader<tokio::net::UnixStream>,
    writer: UnixStream,
    frame: Frame,
    queue: VecDeque<(usize, usize, usize, usize)>,
    /// A frame was announced whole: acknowledge once it is sent.
    ack: bool,
    /// The client has to change its size first.
    resize: Option<(u16, u16)>,
}

impl Updates {
    fn open(conn: Arc<Conn>, (width, height): (u16, u16), dir: &Path) -> anyhow::Result<Updates> {
        let stream = UnixStream::connect(dir.join("control.sock")).context("the session's control socket")?;
        let writer = stream.try_clone()?;
        *conn.control.lock().unwrap() = Some(stream.try_clone()?);
        stream.set_nonblocking(true)?;
        let reader = BufReader::new(tokio::net::UnixStream::from_std(stream)?);
        let frame = Frame::map(&dir.join("frame"), width as usize, height as usize).inspect_err(|e| eprintln!("transom-rdp: {e:#}"))?;
        Ok(Updates { conn, reader, writer, frame, queue: VecDeque::new(), ack: false, resize: None })
    }

    /// The picture has this size: the client is told if it has another
    /// (once for each size: some clients keep theirs).
    fn tell_size(&mut self, size: (u16, u16)) {
        let mut told = self.conn.told.lock().unwrap();
        if told.is_some_and(|t| t != size) {
            *told = Some(size);
            self.resize = Some(size);
        }
    }

    /// The picture ended: someone signed in at the sign-in screen (their
    /// session goes on in its place), or the session is over (false).
    async fn next_source(&mut self) -> anyhow::Result<bool> {
        let outcome = self.conn.outcome.lock().unwrap().take();
        let Some(outcome) = outcome else { return Ok(false) };
        let Ok(Some(who)) = outcome.await else { return Ok(false) };
        self.conn.sign_in(who);
        let conn = self.conn.clone();
        let (size, dir) = tokio::task::spawn_blocking(move || conn.ready()).await??;
        *self = Updates::open(self.conn.clone(), size, &dir)?;
        self.tell_size(size);
        Ok(true)
    }
}

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Updates {
    async fn next_update(&mut self) -> anyhow::Result<Option<DisplayUpdate>> {
        loop {
            if let Some((width, height)) = self.resize.take() {
                return Ok(Some(DisplayUpdate::Resize(DesktopSize { width, height })));
            }
            if let Some((x, y, w, h)) = self.queue.pop_front() {
                let picture = self.frame.bitmap(x, y, w, h);
                // Copied: the compositor may draw the next frame.
                if self.queue.is_empty() && self.ack {
                    self.ack = false;
                    let _ = writeln!(self.writer, "ack");
                }
                if let Some(b) = picture {
                    return Ok(Some(DisplayUpdate::Bitmap(b)));
                }
                continue;
            }
            let mut line = String::new();
            if self.reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                match self.next_source().await {
                    Ok(true) => continue,
                    Ok(false) => return Ok(None),
                    // (An error returned here would only be tried again.)
                    Err(e) => {
                        eprintln!("transom-rdp: {e:#}");
                        return Ok(None);
                    }
                }
            }
            let f: Vec<&str> = line.split_whitespace().collect();
            match f.as_slice() {
                ["frame", x, y, w, h] => {
                    let n = |v: &str| v.parse::<usize>().unwrap_or(0);
                    self.queue.push_back((n(x), n(y), n(w), n(h)));
                }
                ["done"] => {
                    if self.queue.is_empty() {
                        let _ = writeln!(self.writer, "ack");
                    } else {
                        self.ack = true;
                    }
                }
                _ => {}
            }
        }
    }
}

struct Input(Arc<Conn>);

/// A PC keyboard's scan code (set 1, as RDP sends it) to Linux's key code.
fn linux_key(code: u8, extended: bool) -> Option<u32> {
    if !extended {
        return (code != 0).then_some(u32::from(code));
    }
    Some(match code {
        0x1c => 96,  // keypad Enter
        0x1d => 97,  // right Ctrl
        0x35 => 98,  // keypad /
        0x37 => 99,  // Print Screen
        0x38 => 100, // right Alt (AltGr)
        0x47 => 102, // Home
        0x48 => 103, // Up
        0x49 => 104, // Page Up
        0x4b => 105, // Left
        0x4d => 106, // Right
        0x4f => 107, // End
        0x50 => 108, // Down
        0x51 => 109, // Page Down
        0x52 => 110, // Insert
        0x53 => 111, // Delete
        0x5b => 125, // left Windows
        0x5c => 126, // right Windows
        0x5d => 127, // Menu
        _ => return None,
    })
}

impl RdpServerInputHandler for Input {
    fn keyboard(&mut self, event: KeyboardEvent) {
        let (code, extended, down) = match event {
            KeyboardEvent::Pressed { code, extended } => (code, extended, 1),
            KeyboardEvent::Released { code, extended } => (code, extended, 0),
            _ => return,
        };
        if let Some(k) = linux_key(code, extended) {
            self.0.send(&format!("key {k} {down}"));
        }
    }

    fn mouse(&mut self, event: MouseEvent) {
        let line = match event {
            MouseEvent::Move { x, y } => format!("move {x} {y}"),
            MouseEvent::LeftPressed => "button 272 1".into(),
            MouseEvent::LeftReleased => "button 272 0".into(),
            MouseEvent::RightPressed => "button 273 1".into(),
            MouseEvent::RightReleased => "button 273 0".into(),
            MouseEvent::MiddlePressed => "button 274 1".into(),
            MouseEvent::MiddleReleased => "button 274 0".into(),
            MouseEvent::Button4Pressed => "button 275 1".into(),
            MouseEvent::Button4Released => "button 275 0".into(),
            MouseEvent::Button5Pressed => "button 276 1".into(),
            MouseEvent::Button5Released => "button 276 0".into(),
            // RDP: positive is away from you (up); Wayland: positive is down.
            MouseEvent::VerticalScroll { value } => format!("wheel {} 0", -f64::from(value) / 120.0),
            MouseEvent::Scroll { x, y } => format!("wheel {} {}", -f64::from(y) / 120.0, f64::from(x) / 120.0),
            MouseEvent::RelMove { .. } => return,
        };
        self.0.send(&line);
    }
}

/// The TLS certificate and key, made with openssl the first time (the
/// client shows its fingerprint to confirm).
fn certificate() -> anyhow::Result<(PathBuf, PathBuf)> {
    let dir = Path::new(CERT_DIR);
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    if cert.exists() && key.exists() {
        return Ok((cert, key));
    }
    std::fs::create_dir_all(dir)?;
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_else(|_| "transom".into());
    let ok = Command::new("/usr/bin/openssl")
        .args(["req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256", "-days", "3650", "-subj"])
        .arg(format!("/CN={}", host.trim()))
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        bail!("openssl couldn't make the remote desktop's certificate");
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600))?;
    Ok((cert, key))
}

/// A client that has gone without a word is noticed: within a minute or two
/// of silence, or of sending it what it doesn't acknowledge.
fn watch_over(stream: &tokio::net::TcpStream) {
    use std::os::fd::AsRawFd;
    let _ = stream.set_nodelay(true);
    let set = |level, name, value: libc::c_int| unsafe {
        libc::setsockopt(stream.as_raw_fd(), level, name, (&raw const value).cast(), size_of::<libc::c_int>() as libc::socklen_t);
    };
    set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 30);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 10);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 4);
    set(libc::IPPROTO_TCP, libc::TCP_USER_TIMEOUT, 60_000);
}

/// One connection, from its first byte to its end.
async fn connection(stream: tokio::net::TcpStream, tls: tokio_rustls::TlsAcceptor, shared: Arc<Shared>, link: oneshot::Receiver<tokio::task::AbortHandle>) {
    let id = shared.next.fetch_add(1, Ordering::SeqCst) + 1;
    let conn = Arc::new(Conn {
        shared,
        id,
        link: Mutex::new(None),
        signed: Mutex::new(None),
        is_signed: AtomicBool::new(false),
        showing: AtomicBool::new(false),
        hint: Mutex::new(Default::default()),
        outcome: Mutex::new(None),
        client: Mutex::new(None),
        told: Mutex::new(None),
        source: Mutex::new(None),
        control: Mutex::new(None),
    });
    // However this ends (the task cut short too), its places are freed.
    struct Over(Arc<Conn>);
    impl Drop for Over {
        fn drop(&mut self) {
            let c = self.0.clone();
            // (Ending the sign-in screen takes a moment.)
            std::thread::spawn(move || c.over());
        }
    }
    let _over = Over(conn.clone());
    watch_over(&stream);
    let mut server = RdpServer::builder()
        .with_addr(([0, 0, 0, 0], PORT))
        .with_tls(tls)
        .with_input_handler(Input(conn.clone()))
        .with_display_handler(Display(conn.clone()))
        .with_credential_validator(Some(Arc::new(Validator(conn.clone()))))
        .with_honor_client_desktop_size(true)
        .build();
    let Ok(abort) = link.await else { return };
    *conn.link.lock().unwrap() = Some(Link { id, quit: server.event_sender().clone(), abort });
    let late = async {
        tokio::time::sleep(HANDSHAKE).await;
        if conn.showing.load(Ordering::SeqCst) {
            tokio::time::sleep(SIGN_IN).await;
            if conn.is_signed.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
        }
    };
    let result = tokio::select! {
        r = server.run_connection(stream) => r,
        () = late => Err(anyhow!("nobody signed in")),
    };
    // (Windows' client connects once just to look at the certificate, and
    // closes without a word when its window is closed: neither is a fault.)
    let who = conn.signed.lock().unwrap().as_ref().map(|w| w.0.clone());
    match (who, result) {
        (Some(name), _) => eprintln!("transom-rdp: {name} disconnected"),
        (None, Err(e)) if conn.showing.load(Ordering::SeqCst) => eprintln!("transom-rdp: the sign-in screen closed: {e:#}"),
        _ => {}
    }
}

pub fn run() -> anyhow::Result<()> {
    // IronRDP's own warnings go to the service's log (TRANSOM_RDP_LOG=debug for more).
    let filter = tracing_subscriber::EnvFilter::try_from_env("TRANSOM_RDP_LOG").unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).without_time().try_init();
    let (cert, key) = certificate()?;
    let tls = TlsIdentityCtx::init_from_paths(&cert, &key)?;
    let acceptor = tls.make_acceptor()?;
    let shared = Arc::new(Shared::default());
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&rt, async move {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, PORT)).await.with_context(|| format!("port {PORT}"))?;
        eprintln!("transom-rdp: listening on port {PORT}");
        loop {
            let stream = match listener.accept().await {
                Ok((s, _)) => s,
                Err(e) => {
                    eprintln!("transom-rdp: {e}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
            };
            if shared.waiting.load(Ordering::SeqCst) >= WAITING_AT_MOST {
                continue;
            }
            shared.waiting.fetch_add(1, Ordering::SeqCst);
            // (Not Send: the library's connection stays on this thread.)
            let (tx, rx) = oneshot::channel();
            let task = tokio::task::spawn_local(connection(stream, acceptor.clone(), shared.clone(), rx));
            let _ = tx.send(task.abort_handle());
        }
    })
}
