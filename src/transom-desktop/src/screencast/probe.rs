//! `transom-desktop screencast-probe`: a screen-sharing app for the tests
//! (docs/screen-sharing.md, "Tests"). It does what Chromium does: asks
//! xdg-desktop-portal's ScreenCast portal (CreateSession, SelectSources,
//! Start: the person, or the test's keys, choose on the picker), opens the
//! PipeWire connection the portal hands it (which sees only the shared
//! node) and reads frames, printing one line a second:
//!
//!   PROBE frames=123 size=1024x768 centre=#20a060 top=#101010 low=#20a060 format=BGRx
//!
//! (top and low: the middle column a twentieth from the top and 29/32
//! down, so a picture upside down shows.)
//!
//! then PROBE-ENDED when the share ends (Stop on the taskbar), or
//! PROBE-DONE after --seconds. --types 1 (screens), 2 (windows) or 3.
//! Not for people: it shares nothing anywhere.
//!
//! The other portals the tests reach the same way (an app's call, through
//! xdg-desktop-portal):
//!
//!   --screenshot [--interactive]   Screenshot: PROBE-SHOT <response> <uri>
//!   --pick-color                   PickColor: PROBE-COLOR <response> #rrggbb
//!   --direct SERIAL                no portal: the program's own PipeWire
//!                                  connection asks for the node with that
//!                                  serial (what a sandbox must not get)
//!   --camera                       Camera's AccessCamera (from a Flatpak
//!                                  app it asks the Access question):
//!                                  PROBE-CAMERA <response>
//!   --camera --frames              and, when allowed, the camera's
//!                                  PipeWire connection (OpenPipeWireRemote):
//!                                  PROBE-CAMERA-NODES <count> <classes>
//!                                  (what it sees), then the first
//!                                  camera's frames, as for a share

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::spa;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.ScreenCast";

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Calls a portal method that answers through a Request object's
/// Response signal, and waits for it.
fn request(conn: &Connection, method: &str, token: &str, call: impl FnOnce(&Connection) -> zbus::Result<zbus::message::Message>) -> Result<(u32, HashMap<String, OwnedValue>), String> {
    let sender = conn.unique_name().map(|n| n.to_string()).unwrap_or_default();
    let path = format!("{PATH}/request/{}/{token}", sender.trim_start_matches(':').replace('.', "_"));
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.freedesktop.portal.Request").map_err(|e| e.to_string())?.member("Response").map_err(|e| e.to_string())?.path(path.as_str()).map_err(|e| e.to_string())?.build();
    let mut it = zbus::blocking::MessageIterator::for_match_rule(rule, conn, Some(4)).map_err(|e| e.to_string())?;
    call(conn).map_err(|e| format!("{method}: {e}"))?;
    let m = it.next().ok_or("no response")?.map_err(|e| e.to_string())?;
    m.body().deserialize::<(u32, HashMap<String, OwnedValue>)>().map_err(|e| e.to_string())
}

fn opt(v: Value<'_>) -> OwnedValue {
    v.try_to_owned().expect("plain values convert")
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    let types: u32 = arg(&args, "--types").and_then(|v| v.parse().ok()).unwrap_or(1);
    let seconds: u64 = arg(&args, "--seconds").and_then(|v| v.parse().ok()).unwrap_or(30);
    let every: u64 = arg(&args, "--every").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let cursor: u32 = if args.iter().any(|a| a == "--cursor") { 2 } else { 1 };
    let conn = Connection::session().map_err(|e| format!("no session bus: {e}"))?;
    let has = |name: &str| args.iter().any(|a| a == name);
    if let Some(serial) = arg(&args, "--direct") {
        println!("PROBE-DIRECT target={serial}");
        return consume(Via::Direct(serial), Duration::from_secs(seconds), every);
    }
    if has("--screenshot") {
        let mut o = HashMap::new();
        o.insert("handle_token", opt(Value::from("probeshot")));
        o.insert("interactive", opt(Value::Bool(has("--interactive"))));
        let (r, res) = request(&conn, "Screenshot", "probeshot", |c| c.call_method(Some(DEST), PATH, Some("org.freedesktop.portal.Screenshot"), "Screenshot", &("", o)))?;
        let uri = res.get("uri").and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
        println!("PROBE-SHOT {r} {uri}");
        return Ok(());
    }
    if has("--pick-color") {
        let mut o = HashMap::new();
        o.insert("handle_token", opt(Value::from("probecolor")));
        let (r, res) = request(&conn, "PickColor", "probecolor", |c| c.call_method(Some(DEST), PATH, Some("org.freedesktop.portal.Screenshot"), "PickColor", &("", o)))?;
        let (red, green, blue) = res.get("color").and_then(|v| <(f64, f64, f64)>::try_from(v.clone()).ok()).unwrap_or_default();
        let b = |x: f64| (x * 255.0).round().clamp(0.0, 255.0) as u8;
        println!("PROBE-COLOR {r} #{:02x}{:02x}{:02x}", b(red), b(green), b(blue));
        return Ok(());
    }
    if has("--camera") {
        let mut o = HashMap::new();
        o.insert("handle_token", opt(Value::from("probecamera")));
        let (r, _) = request(&conn, "AccessCamera", "probecamera", |c| c.call_method(Some(DEST), PATH, Some("org.freedesktop.portal.Camera"), "AccessCamera", &(o,)))?;
        println!("PROBE-CAMERA {r}");
        if r != 0 || !has("--frames") {
            return Ok(());
        }
        // What an app does after Allow: the camera's own PipeWire
        // connection, made by xdg-desktop-portal (WirePlumber grants it
        // the cameras only), then a stream from a camera on it.
        let reply = conn
            .call_method(Some(DEST), PATH, Some("org.freedesktop.portal.Camera"), "OpenPipeWireRemote", &(HashMap::<String, OwnedValue>::new(),))
            .map_err(|e| format!("Camera OpenPipeWireRemote: {e}"))?;
        let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().map_err(|e| e.to_string())?;
        return consume(Via::Camera(OwnedFd::from(fd)), Duration::from_secs(seconds), every);
    }

    let mut o = HashMap::new();
    o.insert("handle_token", opt(Value::from("probe1")));
    o.insert("session_handle_token", opt(Value::from("probesession")));
    let (r, res) = request(&conn, "CreateSession", "probe1", |c| c.call_method(Some(DEST), PATH, Some(IFACE), "CreateSession", &(o,)))?;
    if r != 0 {
        return Err(format!("CreateSession answered {r}"));
    }
    let session: String = res.get("session_handle").and_then(|v| String::try_from(v.clone()).ok()).ok_or("no session handle")?;
    let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;

    let mut o = HashMap::new();
    o.insert("handle_token", opt(Value::from("probe2")));
    o.insert("types", opt(Value::U32(types)));
    o.insert("cursor_mode", opt(Value::U32(cursor)));
    let (r, _) = request(&conn, "SelectSources", "probe2", |c| c.call_method(Some(DEST), PATH, Some(IFACE), "SelectSources", &(&session, o)))?;
    if r != 0 {
        return Err(format!("SelectSources answered {r}"));
    }
    println!("PROBE-ASKING");
    let mut o = HashMap::new();
    o.insert("handle_token", opt(Value::from("probe3")));
    let (r, res) = request(&conn, "Start", "probe3", |c| c.call_method(Some(DEST), PATH, Some(IFACE), "Start", &(&session, "", o)))?;
    if r != 0 {
        println!("PROBE-REFUSED {r}");
        return Ok(());
    }
    let streams: Vec<(u32, HashMap<String, OwnedValue>)> = res.get("streams").and_then(|v| <Vec<(u32, HashMap<String, OwnedValue>)>>::try_from(v.clone()).ok()).ok_or("no streams")?;
    let node = streams.first().map(|s| s.0).ok_or("no stream")?;
    println!("PROBE-STARTED node={node} streams={}", streams.len());
    let asked = Instant::now();
    let reply = conn.call_method(Some(DEST), PATH, Some(IFACE), "OpenPipeWireRemote", &(&session, HashMap::<String, OwnedValue>::new())).map_err(|e| format!("OpenPipeWireRemote: {e}"))?;
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().map_err(|e| e.to_string())?;
    // How long the portal took to make the app's PipeWire connection.
    println!("PROBE-REMOTE ms={}", asked.elapsed().as_millis());
    // The portal tells an app its share ended (Stop on the taskbar, the
    // window closed) by closing the session, as Chromium hears it; the
    // stream itself only loses its source.
    let closed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let closed = closed.clone();
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.freedesktop.portal.Session").map_err(|e| e.to_string())?.member("Closed").map_err(|e| e.to_string())?.path(session.as_str()).map_err(|e| e.to_string())?.build();
        let it = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, Some(4)).map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            if it.into_iter().next().is_some() {
                closed.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
    }
    CLOSED.with(|c| *c.borrow_mut() = Some(closed));
    consume(Via::Portal(OwnedFd::from(fd), node), Duration::from_secs(seconds), every)
}

thread_local! {
    /// Set when the portal closed the session (the share ended).
    static CLOSED: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

fn session_closed() -> bool {
    CLOSED.with(|c| c.borrow().as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::SeqCst)))
}

#[derive(Default)]
struct Seen {
    frames: u64,
    format: Option<(spa::param::video::VideoFormat, u32, u32)>,
    centre: Option<(u8, u8, u8)>,
    /// Pixels near the top (a twentieth down) and near the bottom (29/32
    /// down) in the middle column: a picture upside down shows there.
    top: Option<(u8, u8, u8)>,
    low: Option<(u8, u8, u8)>,
    ended: bool,
    /// Why the stream ended (its last state), when it did by itself.
    why: String,
}

/// Where the frames come from: the portal's connection and its node, or
/// (`--direct SERIAL`, for the sandbox tests) the program's own PipeWire
/// connection, asking the session manager to link a node it names.
enum Via {
    Portal(OwnedFd, u32),
    Direct(String),
    /// The Camera portal's connection: the first video source it sees.
    Camera(OwnedFd),
}

/// A node a connection sees: its media class, media role and object serial.
#[derive(Clone)]
struct NodeSeen {
    class: String,
    role: String,
    serial: String,
}

/// The nodes a connection sees, after a round trip (the registry lists
/// only what the connection may see; a node whose permissions change
/// meanwhile is removed and announced again, so they are kept by id).
fn list_nodes(mainloop: &pw::main_loop::MainLoopRc, core: &pw::core::CoreRc) -> Result<Vec<NodeSeen>, String> {
    let registry = core.get_registry().map_err(|e| e.to_string())?;
    let nodes = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeMap::<u32, NodeSeen>::new()));
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let pending = core.sync(0).map_err(|e| e.to_string())?;
    let _core_listener = {
        let done = done.clone();
        core.add_listener_local()
            .done(move |id, seq| {
                if id == pw::core::PW_ID_CORE && seq == pending {
                    done.set(true);
                }
            })
            .register()
    };
    let _reg_listener = {
        let (added, removed) = (nodes.clone(), nodes.clone());
        registry
            .add_listener_local()
            .global(move |g| {
                if g.type_ == pw::types::ObjectType::Node {
                    let get = |k: &str| g.props.and_then(|p| p.get(k)).unwrap_or("").to_string();
                    added.borrow_mut().insert(g.id, NodeSeen { class: get("media.class"), role: get("media.role"), serial: get("object.serial") });
                }
            })
            .global_remove(move |id| {
                removed.borrow_mut().remove(&id);
            })
            .register()
    };
    let start = Instant::now();
    while !done.get() && start.elapsed() < Duration::from_secs(5) {
        mainloop.loop_().iterate(pw::loop_::Timeout::Finite(Duration::from_millis(100)));
    }
    let v = nodes.borrow().values().cloned().collect();
    Ok(v)
}

fn consume(via: Via, how_long: Duration, every: u64) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| e.to_string())?;
    let camera = matches!(via, Via::Camera(_));
    let (core, node, target) = match via {
        Via::Portal(fd, node) => (context.connect_fd_rc(fd, None).map_err(|e| e.to_string())?, Some(node), None),
        Via::Direct(serial) => (context.connect_rc(None).map_err(|e| e.to_string())?, None, Some(serial)),
        Via::Camera(fd) => {
            let core = context.connect_fd_rc(fd, None).map_err(|e| e.to_string())?;
            let nodes = list_nodes(&mainloop, &core)?;
            let classes: Vec<&str> = nodes.iter().map(|n| if n.class.is_empty() { "?" } else { n.class.as_str() }).collect();
            println!("PROBE-CAMERA-NODES {} {}", nodes.len(), classes.join(","));
            // A camera (WirePlumber gives a webcam's node the role Camera),
            // never just any video source the connection may see.
            let cam = nodes.iter().find(|n| n.class == "Video/Source" && n.role == "Camera").ok_or("the camera's connection sees no camera")?;
            (core, None, Some(cam.serial.clone()))
        }
    };
    let role = if camera { "Camera" } else { "Screen" };
    let mut props = pw::properties::properties! { *pw::keys::MEDIA_TYPE => "Video", *pw::keys::MEDIA_CATEGORY => "Capture", *pw::keys::MEDIA_ROLE => role };
    if let Some(t) = &target {
        props.insert("target.object", t.as_str());
    }
    let stream = pw::stream::StreamRc::new(core, "transom-screencast-probe", props).map_err(|e| e.to_string())?;
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Seen::default()));
    let listener = stream
        .add_local_listener_with_user_data(seen.clone())
        .state_changed(|_, s, old, new| {
            let mut st = s.borrow_mut();
            match &new {
                pw::stream::StreamState::Error(e) => {
                    st.ended = true;
                    st.why = format!("error {e:?} (was {old:?})");
                }
                pw::stream::StreamState::Unconnected => {
                    st.ended = true;
                    st.why = format!("unconnected (was {old:?})");
                }
                _ => {}
            }
        })
        .param_changed(|stream, s, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let mut info = spa::param::video::VideoInfoRaw::new();
            if info.parse(param).is_ok() {
                s.borrow_mut().format = Some((info.format(), info.size().width, info.size().height));
                // The buffers it can take (a camera's V4L2 node needs to
                // be told; a share's portal stream allocates its own).
                let _ = stream.update_params(&mut super::formats::pods(&[super::formats::consumer_buffer_params()]));
            }
        })
        .process(|stream, s| {
            let Some(mut b) = stream.dequeue_buffer() else { return };
            let mut st = s.borrow_mut();
            let Some((fmt, w, h)) = st.format else { return };
            let datas = b.datas_mut();
            let Some(d) = datas.first_mut() else { return };
            let stride = d.chunk().stride().max(0) as usize;
            let size = d.chunk().size() as usize;
            if size == 0 {
                return;
            }
            let Some(px) = d.data() else { return };
            let at = |y: usize| -> Option<(u8, u8, u8)> {
                let i = y * stride + (w as usize / 2) * 4;
                if i + 3 >= px.len() {
                    return None;
                }
                use spa::param::video::VideoFormat as F;
                Some(match fmt {
                    F::BGRx | F::BGRA => (px[i + 2], px[i + 1], px[i]),
                    // A camera's YUYV: two pixels in four bytes.
                    F::YUY2 => {
                        let j = y * stride + (w as usize / 2 & !1) * 2;
                        yuv_to_rgb(px[j], px[j + 1], px[j + 3])
                    }
                    _ => (px[i], px[i + 1], px[i + 2]),
                })
            };
            let h = h as usize;
            if let Some(c) = at(h / 2) {
                st.centre = Some(c);
            }
            st.top = at(h / 20).or(st.top);
            st.low = at(h * 29 / 32).or(st.low);
            st.frames += 1;
        })
        .register()
        .map_err(|e| e.to_string())?;
    let params = probe_formats(camera);
    stream
        .connect(spa::utils::Direction::Input, node, pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS, &mut super::formats::pods(&params))
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut last = Instant::now();
    loop {
        mainloop.loop_().iterate(pw::loop_::Timeout::Finite(Duration::from_millis(100)));
        let st = seen.borrow();
        if last.elapsed() >= Duration::from_secs(every) {
            last = Instant::now();
            let (f, w, h) = st.format.map_or(("?".to_string(), 0, 0), |(f, w, h)| (format!("{f:?}"), w, h));
            let hex = |p: Option<(u8, u8, u8)>| p.map_or("none".to_string(), |(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"));
            println!("PROBE frames={} size={w}x{h} centre={} top={} low={} format={f}", st.frames, hex(st.centre), hex(st.top), hex(st.low));
        }
        if st.ended || session_closed() {
            let why = if session_closed() { "the portal closed the session".to_string() } else { st.why.clone() };
            println!("PROBE-ENDED frames={}", st.frames);
            println!("PROBE-WHY {why}");
            break;
        }
        if start.elapsed() >= how_long {
            println!("PROBE-DONE frames={}", st.frames);
            break;
        }
    }
    drop(listener);
    Ok(())
}

/// BT.601 (studio range) to RGB, for a camera's YUYV pixel.
fn yuv_to_rgb(y: u8, u: u8, v: u8) -> (u8, u8, u8) {
    let (c, d, e) = (y as f32 - 16.0, u as f32 - 128.0, v as f32 - 128.0);
    let k = |x: f32| x.round().clamp(0.0, 255.0) as u8;
    (k(1.164 * c + 1.596 * e), k(1.164 * c - 0.392 * d - 0.813 * e), k(1.164 * c + 2.017 * d))
}

/// What the probe takes: the four 8-bit formats (and, from a camera,
/// YUYV, what webcams give), any size and rate (30 a second preferred: a
/// camera would otherwise settle on its slowest; a share's stream has a
/// variable rate and keeps it), no modifier (so the producer gives memory
/// it can read).
fn probe_formats(camera: bool) -> Vec<Vec<u8>> {
    use spa::param::format::{FormatProperties as K, MediaSubtype, MediaType};
    use spa::param::video::VideoFormat as F;
    use spa::pod::{serialize::PodSerializer, ChoiceValue, Object, Property, PropertyFlags, Value};
    use spa::utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes};
    let p = |key: u32, value: Value| Property { key, flags: PropertyFlags::empty(), value };
    let obj = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: vec![
            p(K::MediaType.as_raw(), Value::Id(Id(MediaType::Video.as_raw()))),
            p(K::MediaSubtype.as_raw(), Value::Id(Id(MediaSubtype::Raw.as_raw()))),
            p(K::VideoFormat.as_raw(), Value::Choice(ChoiceValue::Id(Choice(ChoiceFlags::empty(), ChoiceEnum::Enum { default: Id(F::BGRx.as_raw()), alternatives: [F::BGRx, F::BGRA, F::RGBx, F::RGBA].into_iter().chain(camera.then_some(F::YUY2)).map(|f| Id(f.as_raw())).collect() })))),
            p(K::VideoSize.as_raw(), Value::Choice(ChoiceValue::Rectangle(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: Rectangle { width: 1280, height: 720 }, min: Rectangle { width: 1, height: 1 }, max: Rectangle { width: 16384, height: 16384 } })))),
            p(K::VideoFramerate.as_raw(), Value::Choice(ChoiceValue::Fraction(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: Fraction { num: 30, denom: 1 }, min: Fraction { num: 0, denom: 1 }, max: Fraction { num: 1000, denom: 1 } })))),
        ],
    };
    vec![PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(obj)).map(|r| r.0.into_inner()).unwrap_or_default()]
}
