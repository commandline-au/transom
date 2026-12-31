//! The Sonos widget's controller (R16, roadmap step 17's first piece):
//! Sonos speakers on the home network, found by mDNS (`_sonos._tcp`,
//! through avahi, which local network discovery already lets in: no
//! firewall change), and asked and told over UPnP (SOAP over HTTP to port
//! 1400 on the speaker, as Sonos' own apps on the local network do). The
//! widget asks for news only while it can be seen; nothing calls back into
//! the computer.
//!
//! A room is a group's coordinator: what plays, and the play controls,
//! are the group's; the volume is the group's volume.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Speaker {
    pub uuid: String,
    pub room: String,
    /// host:port of its UPnP server.
    pub addr: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    pub coordinator: Speaker,
    /// The other rooms in it.
    pub members: Vec<String>,
    /// Every speaker in it that is a room, the coordinator first (for each
    /// room's own volume, and to take a room out).
    pub speakers: Vec<Speaker>,
}

impl Group {
    /// "Family Room + Office".
    pub fn name(&self) -> String {
        std::iter::once(self.coordinator.room.clone()).chain(self.members.iter().cloned()).collect::<Vec<_>>().join(" + ")
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Playing {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    /// The cover's address (on the speaker), if any.
    pub art: String,
    pub volume: u32,
    pub album: String,
}

const TIMEOUT: Duration = Duration::from_secs(4);

/// The speakers avahi knows of now: (uuid, host:port of their UPnP
/// description). Takes about a second.
pub fn discover() -> Vec<(String, String)> {
    let out = std::process::Command::new("avahi-browse").args(["-rpt", "_sonos._tcp"]).stdin(std::process::Stdio::null()).output();
    let Ok(out) = out else { return Vec::new() };
    parse_browse(&String::from_utf8_lossy(&out.stdout))
}

/// avahi-browse -rpt's resolved lines: `=;if;proto;name;type;domain;host;address;port;"txt" "txt"`.
pub fn parse_browse(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for l in text.lines().filter(|l| l.starts_with("=;")) {
        let f: Vec<&str> = l.splitn(10, ';').collect();
        if f.len() < 10 || f[2] != "IPv4" {
            continue;
        }
        let txt = f[9];
        let value = |k: &str| txt.split('"').find_map(|t| t.strip_prefix(&format!("{k}=")).map(str::to_string));
        let (Some(uuid), Some(loc)) = (value("uuid"), value("location")) else { continue };
        let Some(addr) = loc.strip_prefix("http://").and_then(|r| r.split('/').next()).map(str::to_string) else { continue };
        if !out.iter().any(|(u, _)| *u == uuid) {
            out.push((uuid, addr));
        }
    }
    out
}

/// One HTTP request to a speaker; the answer's body.
fn http(addr: &str, method: &str, path: &str, headers: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    http_within(addr, method, path, headers, body, TIMEOUT)
}

fn http_within(addr: &str, method: &str, path: &str, headers: &str, body: &[u8], wait: Duration) -> Result<Vec<u8>, String> {
    let sa: SocketAddr = addr.to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
    let mut s = TcpStream::connect_timeout(&sa, TIMEOUT).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(wait)).ok();
    s.set_write_timeout(Some(TIMEOUT)).ok();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n", body.len());
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    s.take(8 << 20).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no answer")?;
    let head = String::from_utf8_lossy(&buf[..split]).to_ascii_lowercase();
    let status = head.split_whitespace().nth(1).unwrap_or("");
    let body = buf[split + 4..].to_vec();
    let body = if head.contains("transfer-encoding: chunked") { unchunk(&body) } else { body };
    if status != "200" {
        return Err(format!("the speaker answered {status}"));
    }
    Ok(body)
}

fn unchunk(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some(nl) = b[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[i..i + nl]).split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        i += nl + 2;
        if size == 0 || i + size > b.len() {
            break;
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2;
    }
    out
}

/// A SOAP action on one of the speaker's services; the answer's XML.
fn soap(addr: &str, path: &str, service: &str, action: &str, args: &str) -> Result<String, String> {
    let body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"urn:schemas-upnp-org:service:{service}:1\">{args}</u:{action}></s:Body></s:Envelope>"
    );
    let headers = format!("Content-Type: text/xml; charset=\"utf-8\"\r\nSOAPACTION: \"urn:schemas-upnp-org:service:{service}:1#{action}\"\r\n");
    http(addr, "POST", path, &headers, body.as_bytes()).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The text of the first `<tag>`, entities decoded.
pub fn tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    // The whole name: <upnp:album> is not <upnp:albumArtURI>.
    let mut from = 0;
    let start = loop {
        let at = xml[from..].find(&open)? + from;
        if matches!(xml[at + open.len()..].chars().next(), Some('>' | ' ' | '/' | '\t' | '\n' | '\r')) {
            break at;
        }
        from = at + open.len();
    };
    let after = xml[start..].find('>')? + start + 1;
    if xml[start..after].ends_with("/>") {
        return Some(String::new());
    }
    let end = xml[after..].find(&format!("</{tag}>"))? + after;
    Some(unescape(&xml[after..end]))
}

pub fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// An attribute of an XML element's text (`Name="value"`).
fn attr(el: &str, name: &str) -> String {
    let k = format!(" {name}=\"");
    el.find(&k).map(|i| i + k.len()).and_then(|i| el[i..].find('"').map(|j| unescape(&el[i..i + j]))).unwrap_or_default()
}

/// The household's groups, as one of its speakers says (ZoneGroupTopology).
pub fn groups(addr: &str) -> Result<Vec<Group>, String> {
    let x = soap(addr, "/ZoneGroupTopology/Control", "ZoneGroupTopology", "GetZoneGroupState", "")?;
    let state = tag(&x, "ZoneGroupState").ok_or("no zone group state")?;
    Ok(parse_groups(&state))
}

pub fn parse_groups(state: &str) -> Vec<Group> {
    let mut out = Vec::new();
    for part in state.split("<ZoneGroup ").skip(1) {
        let head = &part[..part.find('>').unwrap_or(part.len())];
        let coordinator = attr(&format!(" {head}"), "Coordinator");
        let mut speakers = Vec::new();
        for m in part.split("<ZoneGroupMember ").skip(1) {
            let el = format!(" {}", &m[..m.find('>').unwrap_or(m.len())]);
            // Hidden members (a stereo pair's other half, a sub) aren't rooms.
            if attr(&el, "Invisible") == "1" {
                continue;
            }
            let loc = attr(&el, "Location");
            let addr = loc.strip_prefix("http://").and_then(|r| r.split('/').next()).unwrap_or("").to_string();
            speakers.push(Speaker { uuid: attr(&el, "UUID"), room: attr(&el, "ZoneName"), addr });
        }
        let Some(c) = speakers.iter().position(|s| s.uuid == coordinator) else { continue };
        let coordinator = speakers.remove(c);
        let mut rest: Vec<Speaker> = Vec::new();
        for sp in speakers {
            if sp.room != coordinator.room && !rest.iter().any(|r| r.room == sp.room) {
                rest.push(sp);
            }
        }
        let members = rest.iter().map(|s| s.room.clone()).collect();
        let speakers = std::iter::once(coordinator.clone()).chain(rest).collect();
        out.push(Group { coordinator, members, speakers });
    }
    out.sort_by(|a, b| a.coordinator.room.cmp(&b.coordinator.room));
    out
}

/// What a group plays now, and its volume.
pub fn playing(addr: &str) -> Result<Playing, String> {
    let t = soap(addr, "/MediaRenderer/AVTransport/Control", "AVTransport", "GetTransportInfo", "<InstanceID>0</InstanceID>")?;
    let p = soap(addr, "/MediaRenderer/AVTransport/Control", "AVTransport", "GetPositionInfo", "<InstanceID>0</InstanceID>")?;
    let v = soap(addr, "/MediaRenderer/GroupRenderingControl/Control", "GroupRenderingControl", "GetGroupVolume", "<InstanceID>0</InstanceID>")
        .or_else(|_| soap(addr, "/MediaRenderer/RenderingControl/Control", "RenderingControl", "GetVolume", "<InstanceID>0</InstanceID><Channel>Master</Channel>"))?;
    let mut out = parse_track(&tag(&p, "TrackMetaData").unwrap_or_default(), addr);
    out.playing = matches!(tag(&t, "CurrentTransportState").as_deref(), Some("PLAYING") | Some("TRANSITIONING"));
    out.volume = tag(&v, "CurrentVolume").and_then(|s| s.parse().ok()).unwrap_or(0);
    Ok(out)
}

/// The track's title, artist and cover from its DIDL-Lite metadata; a
/// radio stream's own "artist - title" line when it sends one.
pub fn parse_track(didl: &str, addr: &str) -> Playing {
    let mut p = Playing { title: tag(didl, "dc:title").unwrap_or_default(), artist: tag(didl, "dc:creator").unwrap_or_default(), album: tag(didl, "upnp:album").unwrap_or_default(), ..Default::default() };
    if let Some(stream) = tag(didl, "r:streamContent").filter(|s| !s.is_empty() && !s.starts_with("x-sonos")) {
        match stream.split_once(" - ") {
            Some((a, t)) if p.artist.is_empty() => {
                p.artist = a.trim().to_string();
                p.title = t.trim().to_string();
            }
            _ => p.artist = stream,
        }
    }
    if let Some(art) = tag(didl, "upnp:albumArtURI").filter(|a| !a.is_empty()) {
        p.art = if art.starts_with("http") { art } else { format!("http://{addr}{art}") };
    }
    // Sonos' placeholder titles for a stream between tracks.
    if p.title.starts_with("x-sonos") || p.title.starts_with("x-rincon") {
        p.title.clear();
    }
    p
}

/// The cover, small enough for the widget (128 px).
pub fn cover(url: &str) -> Option<image::RgbaImage> {
    cover_sized(url, 128)
}

/// The cover, no bigger than `px` square.
pub fn cover_sized(url: &str, px: u32) -> Option<image::RgbaImage> {
    let rest = url.strip_prefix("http://")?;
    let (addr, path) = rest.split_at(rest.find('/')?);
    // A music service's cover is fetched by the speaker first: slower.
    let bytes = http_within(addr, "GET", path, "", b"", Duration::from_secs(10)).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    Some(img.thumbnail(px, px).to_rgba8())
}

/// A play control: play, pause, next, previous, or volume:N.
pub fn command(addr: &str, what: &str) -> Result<(), String> {
    let av = |action: &str, extra: &str| soap(addr, "/MediaRenderer/AVTransport/Control", "AVTransport", action, &format!("<InstanceID>0</InstanceID>{extra}")).map(|_| ());
    match what {
        "play" => av("Play", "<Speed>1</Speed>"),
        "pause" => av("Pause", ""),
        "next" => av("Next", ""),
        "previous" => av("Previous", ""),
        v if v.starts_with("volume:") => {
            let n: u32 = v[7..].parse::<u32>().map_err(|e| e.to_string())?.min(100);
            soap(addr, "/MediaRenderer/GroupRenderingControl/Control", "GroupRenderingControl", "SetGroupVolume", &format!("<InstanceID>0</InstanceID><DesiredVolume>{n}</DesiredVolume>")).map(|_| ())
        }
        other => Err(format!("unknown control {}", escape(other))),
    }
}

// ---- The Speakers app (R16): browsing, the queue, play modes, rooms ------
//
// As Sonos' own apps do on the local network: ContentDirectory's Browse for
// the queue (Q:0), Sonos Favourites (FV:2), Sonos playlists (SQ:) and the
// music library's index (A:ARTIST, A:ALBUM ... and S: for the shared
// folders themselves); AVTransport for the queue and the play modes;
// RenderingControl for one room's own volume.

/// Something to play or open: a track, an album, a playlist, a favourite,
/// a radio station, a library heading.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// The speaker's id for it (Q:0/3, FV:2/7, A:ALBUM/Blue, SQ:4).
    pub id: String,
    pub title: String,
    /// The artist, or for a favourite what it is ("Spotify Playlist").
    pub detail: String,
    pub album: String,
    /// The cover's whole address, if any.
    pub art: String,
    /// upnp:class (object.item.audioItem.musicTrack,
    /// object.container.album.musicAlbum ...); a favourite's is that of
    /// what it stands for.
    pub class: String,
    /// What the speaker is given to play it (res); empty: only opened.
    pub uri: String,
    /// Its DIDL-Lite, as the speaker wants it beside the uri.
    pub meta: String,
}

impl Entry {
    pub fn is_container(&self) -> bool {
        self.class.contains("container")
    }

    /// A stream (a radio station, a live feed): played at once, never put
    /// in the queue.
    pub fn is_stream(&self) -> bool {
        const STREAMS: [&str; 7] = ["x-sonosapi-stream:", "x-sonosapi-radio:", "x-rincon-mp3radio:", "x-sonosapi-hls:", "hls-radio:", "aac:", "x-rincon-stream:"];
        self.class.contains("audioBroadcast") || STREAMS.iter().any(|p| self.uri.starts_with(p))
    }
}

const DIDL_HEAD: &str = r#"<DIDL-Lite xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/" xmlns:r="urn:schemas-rinconnetworks-com:metadata-1-0/" xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/">"#;

/// The items and containers of a Browse answer's DIDL-Lite, in order.
pub fn parse_didl(didl: &str, addr: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut rest = didl;
    loop {
        let item = rest.find("<item ").or_else(|| rest.find("<item>"));
        let cont = rest.find("<container ").or_else(|| rest.find("<container>"));
        let (at, close) = match (item, cont) {
            (Some(i), Some(c)) if c < i => (c, "</container>"),
            (Some(i), _) => (i, "</item>"),
            (None, Some(c)) => (c, "</container>"),
            (None, None) => break,
        };
        let Some(end) = rest[at..].find(close).map(|e| at + e + close.len()) else { break };
        let el = &rest[at..end];
        rest = &rest[end..];
        let head = &el[..el.find('>').unwrap_or(el.len())];
        let mut e = Entry {
            id: attr(head, "id"),
            title: tag(el, "dc:title").unwrap_or_default(),
            detail: tag(el, "dc:creator").or_else(|| tag(el, "upnp:artist")).unwrap_or_default(),
            album: tag(el, "upnp:album").unwrap_or_default(),
            class: tag(el, "upnp:class").unwrap_or_default(),
            uri: tag(el, "res").unwrap_or_default(),
            ..Default::default()
        };
        if let Some(art) = tag(el, "upnp:albumArtURI").filter(|a| !a.is_empty()) {
            e.art = if art.starts_with("http") { art } else { format!("http://{addr}{art}") };
        }
        // A favourite carries what it stands for in r:resMD.
        match tag(el, "r:resMD").filter(|m| !m.is_empty()) {
            Some(md) => {
                if let Some(c) = tag(&md, "upnp:class") {
                    e.class = c;
                }
                if let Some(d) = tag(el, "r:description").filter(|d| !d.is_empty()) {
                    e.detail = d;
                }
                e.meta = md;
            }
            None => e.meta = format!("{DIDL_HEAD}{el}</DIDL-Lite>"),
        }
        out.push(e);
    }
    out
}

/// One page of a container's children, and how many it has in all.
pub fn browse(addr: &str, id: &str, start: u32, count: u32) -> Result<(Vec<Entry>, u32), String> {
    let x = soap(
        addr,
        "/MediaServer/ContentDirectory/Control",
        "ContentDirectory",
        "Browse",
        &format!("<ObjectID>{}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><Filter>*</Filter><StartingIndex>{start}</StartingIndex><RequestedCount>{count}</RequestedCount><SortCriteria></SortCriteria>", escape(id)),
    )?;
    let total = tag(&x, "TotalMatches").and_then(|t| t.parse().ok()).unwrap_or(0);
    Ok((parse_didl(&tag(&x, "Result").unwrap_or_default(), addr), total))
}

fn av(addr: &str, action: &str, extra: &str) -> Result<String, String> {
    soap(addr, "/MediaRenderer/AVTransport/Control", "AVTransport", action, &format!("<InstanceID>0</InstanceID>{extra}"))
}

/// Where a group is in what it plays.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Position {
    /// The queue's track number (from 1), while it plays from the queue.
    pub track: u32,
    /// Seconds: the track's length (0: a stream) and how far in.
    pub length: u32,
    pub at: u32,
    pub on_queue: bool,
}

/// "0:03:12" as seconds.
pub fn secs(t: &str) -> u32 {
    t.split(':').fold(0, |a, p| a * 60 + p.trim().parse::<u32>().unwrap_or(0))
}

/// Seconds as "0:03:12".
pub fn hms(s: u32) -> String {
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

pub fn position(addr: &str) -> Result<Position, String> {
    let p = av(addr, "GetPositionInfo", "")?;
    let m = av(addr, "GetMediaInfo", "")?;
    Ok(Position {
        track: tag(&p, "Track").and_then(|t| t.parse().ok()).unwrap_or(0),
        length: secs(&tag(&p, "TrackDuration").unwrap_or_default()),
        at: secs(&tag(&p, "RelTime").unwrap_or_default()),
        on_queue: tag(&m, "CurrentURI").is_some_and(|u| u.starts_with("x-rincon-queue:")),
    })
}

pub fn seek(addr: &str, to: u32) -> Result<(), String> {
    av(addr, "Seek", &format!("<Unit>REL_TIME</Unit><Target>{}</Target>", hms(to))).map(|_| ())
}

/// Shuffle, and repeat: 0 off, 1 all, 2 the one track.
pub fn play_mode(addr: &str) -> Result<(bool, u8), String> {
    let x = av(addr, "GetTransportSettings", "")?;
    Ok(parse_play_mode(&tag(&x, "PlayMode").unwrap_or_default()))
}

pub fn parse_play_mode(m: &str) -> (bool, u8) {
    match m {
        "SHUFFLE" => (true, 1),
        "SHUFFLE_NOREPEAT" => (true, 0),
        "SHUFFLE_REPEAT_ONE" => (true, 2),
        "REPEAT_ALL" => (false, 1),
        "REPEAT_ONE" => (false, 2),
        _ => (false, 0),
    }
}

pub fn play_mode_name(shuffle: bool, repeat: u8) -> &'static str {
    match (shuffle, repeat) {
        (true, 1) => "SHUFFLE",
        (true, 2) => "SHUFFLE_REPEAT_ONE",
        (true, _) => "SHUFFLE_NOREPEAT",
        (false, 1) => "REPEAT_ALL",
        (false, 2) => "REPEAT_ONE",
        _ => "NORMAL",
    }
}

pub fn set_play_mode(addr: &str, shuffle: bool, repeat: u8) -> Result<(), String> {
    av(addr, "SetPlayMode", &format!("<NewPlayMode>{}</NewPlayMode>", play_mode_name(shuffle, repeat))).map(|_| ())
}

/// The group plays its queue, from track `n` (from 1).
pub fn play_from_queue(addr: &str, uuid: &str, n: u32) -> Result<(), String> {
    av(addr, "SetAVTransportURI", &format!("<CurrentURI>x-rincon-queue:{}#0</CurrentURI><CurrentURIMetaData></CurrentURIMetaData>", escape(uuid)))?;
    av(addr, "Seek", &format!("<Unit>TRACK_NR</Unit><Target>{}</Target>", n.max(1)))?;
    av(addr, "Play", "<Speed>1</Speed>").map(|_| ())
}

/// Takes track `n` (from 1) out of the queue.
pub fn queue_remove(addr: &str, n: u32) -> Result<(), String> {
    av(addr, "RemoveTrackFromQueue", &format!("<ObjectID>Q:0/{n}</ObjectID><UpdateID>0</UpdateID>")).map(|_| ())
}

pub fn queue_clear(addr: &str) -> Result<(), String> {
    av(addr, "RemoveAllTracksFromQueue", "").map(|_| ())
}

/// The queue kept as a Sonos playlist (SQ:) called `title`.
pub fn save_queue(addr: &str, title: &str) -> Result<(), String> {
    av(addr, "SaveQueue", &format!("<Title>{}</Title><ObjectID></ObjectID>", escape(title))).map(|_| ())
}

/// How something is played, as Sonos' apps offer it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    /// Into the queue after what plays now, and played.
    Now,
    /// Into the queue after what plays now.
    Next,
    /// At the queue's end.
    End,
    /// The queue emptied first, then played.
    Replace,
}

/// Plays or queues an entry on a group (`addr` and `uuid`: its coordinator).
pub fn play(addr: &str, uuid: &str, e: &Entry, how: How) -> Result<(), String> {
    if e.uri.is_empty() {
        return Err(format!("{} can't be played", e.title));
    }
    if e.is_stream() {
        av(addr, "SetAVTransportURI", &format!("<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>", escape(&e.uri), escape(&e.meta)))?;
        return av(addr, "Play", "<Speed>1</Speed>").map(|_| ());
    }
    let pos = position(addr).unwrap_or_default();
    if how == How::Replace {
        queue_clear(addr)?;
    }
    let after = matches!(how, How::Now | How::Next) && pos.on_queue && pos.track > 0;
    let (want, next) = if after { (pos.track + 1, 1) } else { (0, 0) };
    let x = av(
        addr,
        "AddURIToQueue",
        &format!("<EnqueuedURI>{}</EnqueuedURI><EnqueuedURIMetaData>{}</EnqueuedURIMetaData><DesiredFirstTrackNumberEnqueued>{want}</DesiredFirstTrackNumberEnqueued><EnqueueAsNext>{next}</EnqueueAsNext>", escape(&e.uri), escape(&e.meta)),
    )?;
    let first = tag(&x, "FirstTrackNumberEnqueued").and_then(|t| t.parse().ok()).unwrap_or(1);
    match how {
        How::Now | How::Replace => play_from_queue(addr, uuid, first),
        _ => Ok(()),
    }
}

fn rendering(addr: &str, action: &str, extra: &str) -> Result<String, String> {
    soap(addr, "/MediaRenderer/RenderingControl/Control", "RenderingControl", action, &format!("<InstanceID>0</InstanceID><Channel>Master</Channel>{extra}"))
}

/// One room's own volume, and whether it is muted.
pub fn room_volume(addr: &str) -> Result<(u32, bool), String> {
    let v = rendering(addr, "GetVolume", "")?;
    let m = rendering(addr, "GetMute", "")?;
    Ok((tag(&v, "CurrentVolume").and_then(|t| t.parse().ok()).unwrap_or(0), tag(&m, "CurrentMute").as_deref() == Some("1")))
}

pub fn set_room_volume(addr: &str, n: u32) -> Result<(), String> {
    rendering(addr, "SetVolume", &format!("<DesiredVolume>{}</DesiredVolume>", n.min(100))).map(|_| ())
}

pub fn set_mute(addr: &str, on: bool) -> Result<(), String> {
    rendering(addr, "SetMute", &format!("<DesiredMute>{}</DesiredMute>", on as u8)).map(|_| ())
}

fn group_rendering(addr: &str, action: &str, extra: &str) -> Result<String, String> {
    soap(addr, "/MediaRenderer/GroupRenderingControl/Control", "GroupRenderingControl", action, &format!("<InstanceID>0</InstanceID>{extra}"))
}

/// Whether the whole group is muted (asked of its coordinator).
pub fn group_mute(addr: &str) -> Result<bool, String> {
    group_rendering(addr, "GetGroupMute", "").map(|x| tag(&x, "CurrentMute").as_deref() == Some("1"))
}

pub fn set_group_mute(addr: &str, on: bool) -> Result<(), String> {
    group_rendering(addr, "SetGroupMute", &format!("<DesiredMute>{}</DesiredMute>", on as u8)).map(|_| ())
}

/// The library searched: `kind` ALBUMARTIST, ALBUM or TRACKS, by the start
/// of a name (as Sonos' own search on the local network).
pub fn search_id(kind: &str, words: &str) -> String {
    let mut q = String::new();
    for b in words.trim().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            q.push(b as char);
        } else {
            q.push_str(&format!("%{b:02X}"));
        }
    }
    format!("A:{kind}:{q}")
}

/// A room joins the group whose coordinator is `uuid`.
pub fn join(addr: &str, uuid: &str) -> Result<(), String> {
    av(addr, "SetAVTransportURI", &format!("<CurrentURI>x-rincon:{}</CurrentURI><CurrentURIMetaData></CurrentURIMetaData>", escape(uuid))).map(|_| ())
}

/// A room leaves its group (and plays on its own).
pub fn leave(addr: &str) -> Result<(), String> {
    av(addr, "BecomeCoordinatorOfStandaloneGroup", "").map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a real speaker, reading only: SONOS=host:1400 cargo test
    /// live_speaker -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_speaker() {
        let addr = std::env::var("SONOS").expect("SONOS=host:1400");
        let g = groups(&addr).unwrap();
        println!("groups: {:?}", g.iter().map(Group::name).collect::<Vec<_>>());
        for grp in &g {
            println!("{}: {:?}", grp.name(), playing(&grp.coordinator.addr));
        }
        // Read only: what Speakers browses.
        for id in ["FV:2", "SQ:", "Q:0", "A:", "A:ALBUMARTIST", "S:"] {
            match browse(&addr, id, 0, 5) {
                Ok((e, total)) => println!("{id}: {total} in all; {:?}", e.iter().map(|e| (&e.id, &e.title, &e.class, e.is_stream(), e.uri.split(':').next().unwrap_or(""))).collect::<Vec<_>>()),
                Err(err) => println!("{id}: {err}"),
            }
        }
        for grp in &g {
            println!("{}: {:?} {:?}", grp.name(), position(&grp.coordinator.addr), play_mode(&grp.coordinator.addr));
            for sp in &grp.speakers {
                println!("  {} {:?}", sp.room, room_volume(&sp.addr));
            }
        }
    }

    #[test]
    #[ignore]
    fn live_cover() {
        // SONOS_COVER=http://host:1400/getaa?...: the cover as Speakers fetches it.
        let url = std::env::var("SONOS_COVER").expect("SONOS_COVER=url");
        let rest = url.strip_prefix("http://").unwrap();
        let (addr, path) = rest.split_at(rest.find('/').unwrap());
        let bytes = http(addr, "GET", path, "", b"");
        println!("bytes: {:?}", bytes.as_ref().map(|b| (b.len(), b.iter().take(4).copied().collect::<Vec<u8>>())));
        println!("picture: {:?}", cover_sized(&url, 272).map(|i| i.dimensions()));
    }

    #[test]
    fn found_by_mdns() {
        // As avahi-browse -rpt answered on the Dell M4700 (2026-12-16), shortened.
        let text = "+;eno1;IPv4;RINCON_000E58A1000101400\\064Family\\032Room;_sonos._tcp;local\n\
=;eno1;IPv6;RINCON_000E58A1000101400\\064Family\\032Room;_sonos._tcp;local;Sonos-000E58A10001.local;fe80::1;1443;\"uuid=RINCON_000E58A1000101400\" \"location=http://10.0.0.65:1400/xml/device_description.xml\"\n\
=;eno1;IPv4;RINCON_000E58A1000101400\\064Family\\032Room;_sonos._tcp;local;Sonos-000E58A10001.local;10.0.0.65;1443;\"vers=5\" \"location=http://10.0.0.65:1400/xml/device_description.xml\" \"uuid=RINCON_000E58A1000101400\"\n\
=;wlp3s0;IPv4;RINCON_000E58A1000101400\\064Family\\032Room;_sonos._tcp;local;Sonos-000E58A10001.local;10.0.0.65;1443;\"location=http://10.0.0.65:1400/xml/device_description.xml\" \"uuid=RINCON_000E58A1000101400\"\n\
=;eno1;IPv4;RINCON_000E58A1000201400\\064Office;_sonos._tcp;local;Sonos-000E58A10002.local;10.0.0.86;1443;\"uuid=RINCON_000E58A1000201400\" \"location=http://10.0.0.86:1400/xml/device_description.xml\"\n";
        assert_eq!(parse_browse(text), vec![("RINCON_000E58A1000101400".to_string(), "10.0.0.65:1400".to_string()), ("RINCON_000E58A1000201400".to_string(), "10.0.0.86:1400".to_string())]);
    }

    #[test]
    fn groups_and_rooms() {
        let state = r#"<ZoneGroupState><ZoneGroups><ZoneGroup Coordinator="RINCON_B" ID="RINCON_B:1"><ZoneGroupMember UUID="RINCON_A" Location="http://10.0.0.5:1400/xml/device_description.xml" ZoneName="Office" SWGen="2"/><ZoneGroupMember UUID="RINCON_B" Location="http://10.0.0.6:1400/xml/device_description.xml" ZoneName="Family Room"/><ZoneGroupMember UUID="RINCON_C" Location="http://10.0.0.7:1400/xml/device_description.xml" ZoneName="Family Room" Invisible="1"/></ZoneGroup><ZoneGroup Coordinator="RINCON_D" ID="RINCON_D:2"><ZoneGroupMember UUID="RINCON_D" Location="http://10.0.0.8:1400/xml/device_description.xml" ZoneName="Kitchen &amp; Dining"/></ZoneGroup></ZoneGroups></ZoneGroupState>"#;
        let g = parse_groups(state);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].coordinator.room, "Family Room");
        assert_eq!(g[0].coordinator.addr, "10.0.0.6:1400");
        assert_eq!(g[0].name(), "Family Room + Office");
        assert_eq!(g[1].name(), "Kitchen & Dining");
    }

    #[test]
    fn tracks() {
        let didl = "<DIDL-Lite><item><dc:title>Song &amp; Dance</dc:title><dc:creator>The Band</dc:creator><upnp:albumArtURI>/getaa?s=1&amp;u=x</upnp:albumArtURI></item></DIDL-Lite>";
        let p = parse_track(didl, "10.0.0.6:1400");
        assert_eq!((p.title.as_str(), p.artist.as_str(), p.art.as_str()), ("Song & Dance", "The Band", "http://10.0.0.6:1400/getaa?s=1&u=x"));
        let radio = "<DIDL-Lite><item><dc:title>x-sonosapi-stream:s1234</dc:title><r:streamContent>Artist Name - Track Name</r:streamContent></item></DIDL-Lite>";
        let p = parse_track(radio, "h:1400");
        assert_eq!((p.title.as_str(), p.artist.as_str()), ("Track Name", "Artist Name"));
        assert_eq!(tag("<a/>", "a").as_deref(), Some(""));
        assert_eq!(unchunk(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n"), b"Wikipedia");
    }

    #[test]
    fn didl_entries() {
        // A favourite (as FV:2 answers: what it stands for in r:resMD), a
        // library album (a container) and a queued track.
        let fav_md = html_escape(r#"<DIDL-Lite xmlns:dc="http://purl.org/dc/elements/1.1/"><item id="F00092020s1" parentID="F00082064" restricted="true"><dc:title>Morning Radio</dc:title><upnp:class>object.item.audioItem.audioBroadcast</upnp:class><desc id="cdudn">SA_RINCON65031_</desc></item></DIDL-Lite>"#);
        let didl = format!(
            r#"<DIDL-Lite><item id="FV:2/7" parentID="FV:2" restricted="false"><dc:title>Morning Radio</dc:title><upnp:class>object.itemobject.item.sonos-favorite</upnp:class><r:ordinal>3</r:ordinal><res protocolInfo="x-sonosapi-stream:*:*:*">x-sonosapi-stream:s1234?sid=254&amp;flags=8224</res><upnp:albumArtURI>https://example.com/logo.png</upnp:albumArtURI><r:type>instantPlay</r:type><r:description>TuneIn</r:description><r:resMD>{fav_md}</r:resMD></item><container id="A:ALBUM/Blue" parentID="A:ALBUM" restricted="true"><dc:title>Blue</dc:title><upnp:class>object.container.album.musicAlbum</upnp:class><res protocolInfo="x-rincon-playlist:*:*:*">x-rincon-playlist:RINCON_X#A:ALBUM/Blue</res><dc:creator>Joni Mitchell</dc:creator><upnp:albumArtURI>/getaa?u=x</upnp:albumArtURI></container><item id="Q:0/2" parentID="Q:0"><res>x-file-cifs://nas/Music/a.flac</res><dc:title>All I Want</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class><dc:creator>Joni Mitchell</dc:creator><upnp:album>Blue</upnp:album></item></DIDL-Lite>"#
        );
        let e = parse_didl(&didl, "10.0.0.5:1400");
        assert_eq!(e.len(), 3);
        assert_eq!((e[0].id.as_str(), e[0].title.as_str(), e[0].detail.as_str()), ("FV:2/7", "Morning Radio", "TuneIn"));
        assert_eq!(e[0].uri, "x-sonosapi-stream:s1234?sid=254&flags=8224");
        assert!(e[0].meta.starts_with("<DIDL-Lite") && e[0].meta.contains("audioBroadcast"));
        assert!(e[0].is_stream() && !e[0].is_container());
        assert!(e[1].is_container() && !e[1].is_stream());
        assert_eq!((e[1].detail.as_str(), e[1].art.as_str()), ("Joni Mitchell", "http://10.0.0.5:1400/getaa?u=x"));
        assert!(e[1].meta.starts_with("<DIDL-Lite") && e[1].meta.contains("id=\"A:ALBUM/Blue\"") && e[1].meta.ends_with("</DIDL-Lite>"));
        assert_eq!((e[2].album.as_str(), e[2].uri.as_str()), ("Blue", "x-file-cifs://nas/Music/a.flac"));
        assert!(!e[2].is_stream());
        // A tag's whole name: the album is not the cover before it.
        assert_eq!(tag("<x><upnp:albumArtURI>/a</upnp:albumArtURI><upnp:album>Blue</upnp:album></x>", "upnp:album").as_deref(), Some("Blue"));
    }

    fn html_escape(s: &str) -> String {
        escape(s)
    }

    #[test]
    fn search_ids() {
        assert_eq!(search_id("ALBUM", " blue moon "), "A:ALBUM:blue%20moon");
        assert_eq!(search_id("TRACKS", "AC/DC"), "A:TRACKS:AC%2FDC");
    }

    #[test]
    fn times_and_modes() {
        assert_eq!(secs("0:03:12"), 192);
        assert_eq!(secs("1:00:01"), 3601);
        assert_eq!(secs("NOT_IMPLEMENTED"), 0);
        assert_eq!(hms(192), "0:03:12");
        for shuffle in [false, true] {
            for repeat in 0..3 {
                assert_eq!(parse_play_mode(play_mode_name(shuffle, repeat)), (shuffle, repeat));
            }
        }
    }

    #[test]
    fn groups_keep_their_speakers() {
        let state = r#"<ZoneGroups><ZoneGroup Coordinator="RINCON_B" ID="RINCON_B:1"><ZoneGroupMember UUID="RINCON_A" Location="http://10.0.0.5:1400/xml/device_description.xml" ZoneName="Office"/><ZoneGroupMember UUID="RINCON_B" Location="http://10.0.0.6:1400/xml/device_description.xml" ZoneName="Family Room"/></ZoneGroup></ZoneGroups>"#;
        let g = parse_groups(state);
        assert_eq!(g[0].speakers.iter().map(|s| (s.room.as_str(), s.addr.as_str())).collect::<Vec<_>>(), vec![("Family Room", "10.0.0.6:1400"), ("Office", "10.0.0.5:1400")]);
    }
}
