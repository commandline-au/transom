//! The pure parts of transom-portal's screen sharing: what the portal's
//! options mean, the pixel formats on each side, and the PipeWire
//! parameters (SPA pods) the stream offers. Kept apart to be unit-tested.

use std::collections::HashMap;

use pipewire::spa;
use spa::pod::{serialize::PodSerializer, ChoiceValue, Object, Pod, Property, PropertyFlags, Value};
use spa::utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes};
use zbus::zvariant::OwnedValue;

/// Source types (the portal's bitmask).
pub const SOURCE_MONITOR: u32 = 1;
pub const SOURCE_WINDOW: u32 = 2;
/// Cursor modes (the portal's bitmask).
pub const CURSOR_HIDDEN: u32 = 1;
pub const CURSOR_EMBEDDED: u32 = 2;

/// DRM fourcc codes the compositor offers.
pub const DRM_ARGB8888: u32 = 0x3432_5241;
pub const DRM_XRGB8888: u32 = 0x3432_5258;
pub const DRM_ABGR8888: u32 = 0x3432_4241;
pub const DRM_XBGR8888: u32 = 0x3432_4258;
pub const DRM_MOD_LINEAR: u64 = 0;
/// wl_shm format codes (ARGB8888 and XRGB8888 are 0 and 1 there).
pub const SHM_ARGB8888: u32 = 0;
pub const SHM_XRGB8888: u32 = 1;

/// What the app asked for in SelectSources.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub types: u32,
    pub multiple: bool,
    pub cursor: u32,
}

impl Default for Selection {
    fn default() -> Selection {
        Selection { types: SOURCE_MONITOR, multiple: false, cursor: CURSOR_HIDDEN }
    }
}

fn get_u32(o: &HashMap<String, OwnedValue>, k: &str) -> Option<u32> {
    o.get(k).and_then(|v| u32::try_from(v).ok())
}

fn get_bool(o: &HashMap<String, OwnedValue>, k: &str) -> Option<bool> {
    o.get(k).and_then(|v| bool::try_from(v).ok())
}

/// SelectSources' options. Unknown types and cursor modes fall back to
/// what Transom offers; persist_mode and restore_data are ignored (nothing
/// is remembered: every share asks).
pub fn selection(o: &HashMap<String, OwnedValue>) -> Selection {
    let d = Selection::default();
    let types = get_u32(o, "types").map(|t| t & (SOURCE_MONITOR | SOURCE_WINDOW)).filter(|t| *t != 0).unwrap_or(d.types);
    let cursor = match get_u32(o, "cursor_mode") {
        Some(CURSOR_EMBEDDED) => CURSOR_EMBEDDED,
        // Metadata (4) isn't offered; the app gets the pointer drawn in,
        // the nearest to what it wanted.
        Some(4) => CURSOR_EMBEDDED,
        _ => d.cursor,
    };
    Selection { types, multiple: get_bool(o, "multiple").unwrap_or(false), cursor }
}

/// The picker's kinds (transom_capture_v1) for portal source types.
pub fn picker_kinds(types: u32) -> u32 {
    let mut k = 0;
    if types & SOURCE_MONITOR != 0 {
        k |= 1;
    }
    if types & SOURCE_WINDOW != 0 {
        k |= 2;
    }
    k
}

/// The portal's source type for a picker kind.
pub fn source_type(kind: u32) -> u32 {
    if kind == 2 { SOURCE_WINDOW } else { SOURCE_MONITOR }
}

/// A SPA video format for a DRM fourcc (same bytes in memory).
pub fn spa_format(drm: u32) -> Option<spa::param::video::VideoFormat> {
    use spa::param::video::VideoFormat as F;
    Some(match drm {
        DRM_ARGB8888 => F::BGRA,
        DRM_XRGB8888 => F::BGRx,
        DRM_ABGR8888 => F::RGBA,
        DRM_XBGR8888 => F::RGBx,
        _ => return None,
    })
}

/// The DRM fourcc and the wl_shm code for a SPA video format.
pub fn drm_of(f: spa::param::video::VideoFormat) -> Option<(u32, u32)> {
    use spa::param::video::VideoFormat as F;
    Some(match f {
        F::BGRA => (DRM_ARGB8888, SHM_ARGB8888),
        F::BGRx => (DRM_XRGB8888, SHM_XRGB8888),
        F::RGBA => (DRM_ABGR8888, DRM_ABGR8888),
        F::RGBx => (DRM_XBGR8888, DRM_XBGR8888),
        _ => return None,
    })
}

/// The wl_shm formats offered as DRM codes (the wl_shm codes 0 and 1
/// are ARGB8888 and XRGB8888).
pub fn shm_to_drm(shm: u32) -> u32 {
    match shm {
        SHM_ARGB8888 => DRM_ARGB8888,
        SHM_XRGB8888 => DRM_XRGB8888,
        other => other,
    }
}

/// What the compositor allows a session (from its constraint events).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Constraints {
    pub width: u32,
    pub height: u32,
    /// DRM codes.
    pub shm: Vec<u32>,
    pub dmabuf_dev: Option<u64>,
    /// DRM code and modifiers.
    pub dmabuf: Vec<(u32, Vec<u64>)>,
}

impl Constraints {
    /// Formats offered as dmabufs: those the compositor can draw into
    /// with the linear layout, which every consumer (Chromium, OBS) can
    /// import or map. Tiled layouts would save the GPU a little; they need
    /// test allocations to agree on a modifier (left for later, the design's
    /// step 6).
    pub fn linear_dmabuf(&self) -> Vec<u32> {
        if self.dmabuf_dev.is_none() {
            return Vec::new();
        }
        self.dmabuf.iter().filter(|(_, m)| m.contains(&DRM_MOD_LINEAR)).map(|(f, _)| *f).collect()
    }
}

fn prop(key: u32, value: Value) -> Property {
    Property { key, flags: PropertyFlags::empty(), value }
}

fn serialize(obj: Object) -> Vec<u8> {
    PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(obj)).map(|r| r.0.into_inner()).unwrap_or_default()
}

/// The EnumFormat parameters: dmabuf formats (with the linear modifier,
/// mandatory) first, then shm formats (no modifier), each at the
/// session's size, any frame rate up to `max_fps` (`fps` wanted).
pub fn format_params(c: &Constraints, max_fps: u32, fps: u32) -> Vec<Vec<u8>> {
    use spa::param::format::{FormatProperties as K, MediaSubtype, MediaType};
    let mut out = Vec::new();
    let linear = c.linear_dmabuf();
    let mut entries: Vec<(spa::param::video::VideoFormat, bool)> = Vec::new();
    for f in &linear {
        if let Some(s) = spa_format(*f) {
            entries.push((s, true));
        }
    }
    for f in &c.shm {
        if let Some(s) = spa_format(*f) {
            if !entries.iter().any(|(e, d)| *e == s && !d) {
                entries.push((s, false));
            }
        }
    }
    for (fmt, dmabuf) in entries {
        let mut props = vec![
            prop(K::MediaType.as_raw(), Value::Id(Id(MediaType::Video.as_raw()))),
            prop(K::MediaSubtype.as_raw(), Value::Id(Id(MediaSubtype::Raw.as_raw()))),
            prop(K::VideoFormat.as_raw(), Value::Id(Id(fmt.as_raw()))),
        ];
        if dmabuf {
            props.push(Property { key: K::VideoModifier.as_raw(), flags: PropertyFlags::MANDATORY, value: Value::Long(DRM_MOD_LINEAR as i64) });
        }
        props.push(prop(K::VideoSize.as_raw(), Value::Rectangle(Rectangle { width: c.width, height: c.height })));
        // Variable rate (frames come when the screen changes), up to max.
        props.push(prop(K::VideoFramerate.as_raw(), Value::Fraction(Fraction { num: 0, denom: 1 })));
        props.push(prop(
            K::VideoMaxFramerate.as_raw(),
            Value::Choice(ChoiceValue::Fraction(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: Fraction { num: fps.min(max_fps), denom: 1 }, min: Fraction { num: 1, denom: 1 }, max: Fraction { num: max_fps, denom: 1 } }))),
        ));
        out.push(serialize(Object { type_: SpaTypes::ObjectParamFormat.as_raw(), id: spa::param::ParamType::EnumFormat.as_raw(), properties: props }));
    }
    out
}

/// The Buffers parameter once a format is chosen: 2 to 8 buffers (4 by
/// default) of one plane, as dmabufs or memfds.
pub fn buffer_params(width: u32, height: u32, dmabuf: bool) -> Vec<u8> {
    use spa::sys as s;
    let stride = width * 4;
    let data_type = if dmabuf { 1 << s::SPA_DATA_DmaBuf } else { 1 << s::SPA_DATA_MemFd };
    let props = vec![
        prop(s::SPA_PARAM_BUFFERS_buffers, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: 4, min: 2, max: 8 })))),
        prop(s::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
        prop(s::SPA_PARAM_BUFFERS_size, Value::Int((stride * height) as i32)),
        prop(s::SPA_PARAM_BUFFERS_stride, Value::Int(stride as i32)),
        prop(s::SPA_PARAM_BUFFERS_dataType, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Flags { default: data_type as i32, flags: vec![data_type as i32] })))),
    ];
    serialize(Object { type_: SpaTypes::ObjectParamBuffers.as_raw(), id: spa::param::ParamType::Buffers.as_raw(), properties: props })
}

/// The Buffers parameter a consumer gives (screencast-probe reading a
/// camera): memory it can map, of any of the kinds a producer may have
/// (a V4L2 source's own buffers, exported as DMA-BUFs, or memory). Without
/// it the camera's node and the probe's stream failed to agree on buffers
/// ("use input buffers: -22").
pub fn consumer_buffer_params() -> Vec<u8> {
    use spa::sys as s;
    let data_type = (1 << s::SPA_DATA_MemPtr) | (1 << s::SPA_DATA_MemFd) | (1 << s::SPA_DATA_DmaBuf);
    let props = vec![
        prop(s::SPA_PARAM_BUFFERS_buffers, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: 4, min: 2, max: 16 })))),
        prop(s::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
        prop(s::SPA_PARAM_BUFFERS_dataType, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Flags { default: data_type as i32, flags: vec![data_type as i32] })))),
    ];
    serialize(Object { type_: SpaTypes::ObjectParamBuffers.as_raw(), id: spa::param::ParamType::Buffers.as_raw(), properties: props })
}

/// The Meta parameter: a header on each buffer (its time stamp).
pub fn header_meta_param() -> Vec<u8> {
    use spa::sys as s;
    let props = vec![prop(s::SPA_PARAM_META_type, Value::Id(Id(s::SPA_META_Header))), prop(s::SPA_PARAM_META_size, Value::Int(std::mem::size_of::<s::spa_meta_header>() as i32))];
    serialize(Object { type_: SpaTypes::ObjectParamMeta.as_raw(), id: spa::param::ParamType::Meta.as_raw(), properties: props })
}

/// Pods from serialized bytes (None for bytes that aren't a pod).
pub fn pods(bytes: &[Vec<u8>]) -> Vec<&Pod> {
    bytes.iter().filter_map(|b| Pod::from_bytes(b)).collect()
}

/// The frame interval for a frame rate (at least 1 fps).
pub fn interval(fps: u32) -> std::time::Duration {
    std::time::Duration::from_micros(1_000_000 / fps.max(1) as u64)
}

/// The most frames a second a share gets: 30 by default (a weak
/// computer's processor encodes every frame the app sends; screen
/// sharing apps use 5 to 30), TRANSOM_SCREENCAST_MAX_FPS for tests and
/// trials, at most 60.
pub fn max_fps() -> u32 {
    std::env::var("TRANSOM_SCREENCAST_MAX_FPS").ok().and_then(|v| v.parse().ok()).unwrap_or(30u32).clamp(1, 60)
}

/// A screenshot's file name, as Windows' Snipping Tool names them:
/// "Screenshot 2026-12-01 104512.png", " (2)" before the extension when
/// that name is taken.
pub fn screenshot_name(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32, n: u32) -> String {
    let base = format!("Screenshot {y:04}-{mo:02}-{d:02} {h:02}{mi:02}{s:02}");
    if n <= 1 { format!("{base}.png") } else { format!("{base} ({n}).png") }
}

/// A free name in `dir` for a screenshot taken now (local time).
pub fn screenshot_path(dir: &std::path::Path) -> std::path::PathBuf {
    let (y, mo, d, h, mi, s, _) = crate::time::local(std::time::SystemTime::now());
    for n in 1..1000 {
        let p = dir.join(screenshot_name(y, mo, d, h, mi, s, n));
        if !p.exists() {
            return p;
        }
    }
    dir.join(screenshot_name(y, mo, d, h, mi, s, 1000))
}

/// The person's screenshot folder: Pictures\Screenshots (made if missing).
pub fn screenshots_dir() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| "/tmp".into());
    let d = home.join("Pictures").join("Screenshots");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value as V;

    fn opts(v: &[(&str, V<'_>)]) -> HashMap<String, OwnedValue> {
        v.iter().map(|(k, x)| (k.to_string(), x.try_to_owned().unwrap())).collect()
    }

    #[test]
    fn select_sources_options() {
        assert_eq!(selection(&HashMap::new()), Selection { types: SOURCE_MONITOR, multiple: false, cursor: CURSOR_HIDDEN });
        let s = selection(&opts(&[("types", V::U32(3)), ("multiple", V::Bool(true)), ("cursor_mode", V::U32(2))]));
        assert_eq!(s, Selection { types: 3, multiple: true, cursor: CURSOR_EMBEDDED });
        // Virtual sources (4) aren't offered; metadata cursors become embedded.
        let s = selection(&opts(&[("types", V::U32(4)), ("cursor_mode", V::U32(4))]));
        assert_eq!(s, Selection { types: SOURCE_MONITOR, multiple: false, cursor: CURSOR_EMBEDDED });
        assert_eq!(picker_kinds(3), 3);
        assert_eq!(picker_kinds(SOURCE_WINDOW), 2);
        assert_eq!(source_type(2), SOURCE_WINDOW);
        assert_eq!(source_type(1), SOURCE_MONITOR);
    }

    #[test]
    fn formats_both_ways() {
        for d in [DRM_ARGB8888, DRM_XRGB8888, DRM_ABGR8888, DRM_XBGR8888] {
            let s = spa_format(d).unwrap();
            assert_eq!(drm_of(s).unwrap().0, d);
        }
        assert_eq!(shm_to_drm(SHM_XRGB8888), DRM_XRGB8888);
        assert_eq!(drm_of(spa::param::video::VideoFormat::BGRx).unwrap().1, SHM_XRGB8888);
        assert!(spa_format(0x1234).is_none());
    }

    #[test]
    fn dmabuf_only_where_linear_works() {
        let mut c = Constraints { width: 1366, height: 768, shm: vec![DRM_XRGB8888, DRM_ARGB8888], dmabuf_dev: Some(0xe280), dmabuf: vec![(DRM_XRGB8888, vec![DRM_MOD_LINEAR, 0x0100_0000_0000_0001]), (DRM_ARGB8888, vec![0x0100_0000_0000_0001])] };
        assert_eq!(c.linear_dmabuf(), vec![DRM_XRGB8888]);
        let p = format_params(&c, 30, 30);
        // one dmabuf entry, two shm entries
        assert_eq!(p.len(), 3);
        for b in &p {
            assert!(Pod::from_bytes(b).is_some(), "not a pod");
        }
        c.dmabuf_dev = None;
        assert!(c.linear_dmabuf().is_empty());
        assert_eq!(format_params(&c, 30, 30).len(), 2);
        assert!(Pod::from_bytes(&buffer_params(1366, 768, false)).is_some());
        assert!(Pod::from_bytes(&header_meta_param()).is_some());
    }

    #[test]
    fn negotiated_format_parses_back() {
        // What PipeWire hands back after negotiation is one of our offers
        // fixated: parse ours with libspa's own parser.
        let c = Constraints { width: 800, height: 600, shm: vec![DRM_XRGB8888], ..Default::default() };
        let p = format_params(&c, 60, 30);
        let mut info = spa::param::video::VideoInfoRaw::new();
        info.parse(Pod::from_bytes(&p[0]).unwrap()).expect("parses");
        assert_eq!(info.format(), spa::param::video::VideoFormat::BGRx);
        assert_eq!((info.size().width, info.size().height), (800, 600));
    }

    #[test]
    fn rates_and_names() {
        assert_eq!(interval(30), std::time::Duration::from_micros(33_333));
        assert_eq!(interval(0), std::time::Duration::from_secs(1));
        assert_eq!(screenshot_name(2026, 12, 2, 14, 30, 15, 1), "Screenshot 2026-12-02 143015.png");
        assert_eq!(screenshot_name(2026, 12, 2, 14, 30, 15, 2), "Screenshot 2026-12-02 143015 (2).png");
    }
}
