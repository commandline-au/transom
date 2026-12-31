#!/usr/bin/env python3
"""Stand-in Sonos speakers for the widget and Speakers tests
(tests/vm/widgets-sonos.ini, tests/vm/speakers.ini), run on the test host:
the VM reaches them at 10.0.2.2, and the tests publish them there by mDNS
(avahi-publish, as real speakers announce themselves) with their
description's address. They answer the UPnP calls the Sonos widget and
Speakers make (R16, src/transom-desktop/src/sonos.rs), as Sonos S2 speakers
answered them on the maintainer's network (2026-12-16).

"Test Room" (PORT) plays its queue (five tracks by Stand-in Band, with a
cover: a 64 px orange PNG); with ROOMS 2, a second room, "Den" (PORT + 1),
is idle. The
household has two Sonos Favourites (a radio station and an album), a
library (one artist, one album of three tracks) and no Sonos playlists
until one is saved. Every change asked for is written to the log as
"ACTION <name> <details>": "ACTION Play", "ACTION SetGroupVolume 30",
"ACTION AddURIToQueue Test Room First Album at 2 next 1".

    sonos-standin.py PORT LOG [ROOMS]
"""
import html
import http.server
import re
import struct
import sys
import threading
import zlib

port = int(sys.argv[1])
log = open(sys.argv[2], "a", buffering=1)
lock = threading.Lock()


def png(w, h, rgb):
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


COVER = png(64, 64, (0xFF, 0x6B, 0x1A))
NS = 'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/" xmlns:r="urn:schemas-rinconnetworks-com:metadata-1-0/" xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/"'


def track(title, n, album="Test Album"):
    return {"title": title, "artist": "Stand-in Band", "album": album, "uri": f"x-file-cifs://nas/Music/{title.replace(' ', '%20')}.flac", "art": f"/getaa?s=1&u=track{n}"}


ALBUM = [track(f"First Song {i}", 10 + i, "First Album") for i in (1, 2, 3)]
UUIDS = {port: "RINCON_TEST0000001400", port + 1: "RINCON_TEST0000002400"}
speakers = {
    port: {"room": "Test Room", "volume": 22, "muted": False, "group": UUIDS[port], "gmute": False, "playing": True, "uri": f"x-rincon-queue:{UUIDS[port]}#0", "track": 1, "mode": "NORMAL", "queue": [track(f"Test Track {i}", i) for i in range(1, 6)], "stream": None},
    port + 1: {"room": "Den", "volume": 15, "muted": False, "group": UUIDS[port + 1], "gmute": False, "playing": False, "uri": "", "track": 0, "mode": "NORMAL", "queue": [], "stream": None},
}
if len(sys.argv) < 4 or sys.argv[3] != "2":
    del speakers[port + 1]
playlists = []
FAVOURITES = [
    {"id": "FV:2/1", "title": "Stand-in Radio", "desc": "TuneIn", "uri": "x-sonosapi-stream:s0001?sid=254&flags=8224&sn=0", "class": "object.item.audioItem.audioBroadcast"},
    {"id": "FV:2/2", "title": "Stand-in Album", "desc": "Music library", "uri": "x-rincon-playlist:RINCON_TEST0000001400#A:ALBUMARTIST/Stand-in Band/First Album", "class": "object.container.album.musicAlbum"},
    {"id": "FV:2/3", "title": "Discover Sonos Radio", "desc": "", "uri": "", "class": "object.container"},
]


def esc(s):
    return html.escape(s, quote=True)


def item_xml(id_, parent, t):
    return (
        f'<item id="{esc(id_)}" parentID="{esc(parent)}" restricted="true"><res protocolInfo="x-file-cifs:*:audio/flac:*">{esc(t["uri"])}</res>'
        f'<upnp:albumArtURI>{esc(t["art"])}</upnp:albumArtURI><dc:title>{esc(t["title"])}</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class>'
        f'<dc:creator>{esc(t["artist"])}</dc:creator><upnp:album>{esc(t["album"])}</upnp:album></item>'
    )


def container_xml(id_, parent, title, uri, cls="object.container", creator=""):
    res = f'<res protocolInfo="x-rincon-playlist:*:*:*">{esc(uri)}</res>' if uri else ""
    who = f"<dc:creator>{esc(creator)}</dc:creator>" if creator else ""
    return f'<container id="{esc(id_)}" parentID="{esc(parent)}" restricted="true"><dc:title>{esc(title)}</dc:title><upnp:class>{cls}</upnp:class>{res}{who}</container>'


def browse(sp, oid):
    """The DIDL-Lite children of an object id."""
    q = speakers[sp]["queue"]
    lib = "x-rincon-playlist:RINCON_TEST0000001400#"
    if oid == "Q:0":
        return [item_xml(f"Q:0/{i + 1}", "Q:0", t) for i, t in enumerate(q)]
    if oid == "FV:2":
        out = []
        for f in FAVOURITES:
            md = f'<DIDL-Lite {NS}><item id="F{f["id"][-1]}" parentID="F0" restricted="true"><dc:title>{esc(f["title"])}</dc:title><upnp:class>{f["class"]}</upnp:class></item></DIDL-Lite>' if f["uri"] else ""
            res = f'<res protocolInfo="*">{esc(f["uri"])}</res>' if f["uri"] else ""
            out.append(f'<item id="{f["id"]}" parentID="FV:2" restricted="false"><dc:title>{esc(f["title"])}</dc:title><upnp:class>object.itemobject.item.sonos-favorite</upnp:class>{res}<r:description>{esc(f["desc"])}</r:description><r:resMD>{esc(md)}</r:resMD></item>')
        return out
    if oid == "SQ:":
        return [container_xml(f"SQ:{i}", "SQ:", p["title"], f"file:///jffs/settings/savedqueues.rson#{i}", "object.container.playlistContainer") for i, p in enumerate(playlists)]
    if oid.startswith("SQ:") and oid[3:].isdigit() and int(oid[3:]) < len(playlists):
        return [item_xml(f"{oid}/{i}", oid, t) for i, t in enumerate(playlists[int(oid[3:])]["tracks"])]
    if oid == "A:":
        return [container_xml(f"A:{k}", "A:", t, lib + f"A:{k}") for k, t in [("ARTIST", "Contributing Artists"), ("ALBUMARTIST", "Artists"), ("ALBUM", "Albums"), ("GENRE", "Genres"), ("TRACKS", "Tracks")]]
    if oid == "A:ALBUMARTIST":
        return [container_xml("A:ALBUMARTIST/Stand-in Band", oid, "Stand-in Band", lib + "A:ALBUMARTIST/Stand-in Band", "object.container.person.musicArtist")]
    if oid in ("A:ALBUMARTIST/Stand-in Band", "A:ALBUM"):
        return [container_xml(f"{oid}/First Album", oid, "First Album", lib + f"{oid}/First Album", "object.container.album.musicAlbum", "Stand-in Band")]
    if oid.endswith("/First Album") or oid == "A:TRACKS":
        return [item_xml(f"{oid}/{i}", oid, t) for i, t in enumerate(ALBUM)]
    m = re.match(r"A:(ALBUMARTIST|ALBUM|TRACKS):(.*)", oid)
    if m:
        words = re.sub(r"%([0-9A-F]{2})", lambda x: chr(int(x.group(1), 16)), m.group(2)).lower()
        kind = m.group(1)
        if kind == "TRACKS":
            return [item_xml(f"A:TRACKS/{i}", "A:TRACKS", t) for i, t in enumerate(ALBUM) if t["title"].lower().startswith(words)]
        if kind == "ALBUM" and "first album".startswith(words):
            return [container_xml("A:ALBUM/First Album", "A:ALBUM", "First Album", lib + "A:ALBUM/First Album", "object.container.album.musicAlbum", "Stand-in Band")]
        if kind == "ALBUMARTIST" and "stand-in band".startswith(words):
            return [container_xml("A:ALBUMARTIST/Stand-in Band", "A:ALBUMARTIST", "Stand-in Band", lib + "A:ALBUMARTIST/Stand-in Band", "object.container.person.musicArtist")]
        return []
    return []


def tracks_for(uri, md):
    """What AddURIToQueue puts in the queue."""
    if "First Album" in uri:
        return [dict(t) for t in ALBUM]
    m = re.match(r"file:///jffs/settings/savedqueues.rson#(\d+)", uri)
    if m and int(m.group(1)) < len(playlists):
        return [dict(t) for t in playlists[int(m.group(1))]["tracks"]]
    title = re.search(r"<dc:title>(.*?)</dc:title>", md)
    return [{"title": html.unescape(title.group(1)) if title else uri, "artist": "Stand-in Band", "album": "", "uri": uri, "art": "/getaa?s=1&u=x"}]


def envelope(action, service, body):
    return (
        '<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body>'
        f'<u:{action}Response xmlns:u="urn:schemas-upnp-org:service:{service}:1">{body}</u:{action}Response></s:Body></s:Envelope>'
    )


def arg(body, name):
    m = re.search(rf"<{name}>(.*?)</{name}>", body, re.S)
    return html.unescape(m.group(1)) if m else ""


def handler(sp):
    me = speakers[sp]

    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def send(self, body, ctype='text/xml; charset="utf-8"'):
            b = body if isinstance(body, bytes) else body.encode()
            self.send_response(200)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            self.wfile.write(b)

        def do_GET(self):
            if self.path.startswith("/getaa"):
                log.write("COVER\n")
                return self.send(COVER, "image/png")
            if self.path.startswith("/xml/device_description.xml"):
                return self.send(f"<root><device><roomName>{me['room']}</roomName><UDN>uuid:{UUIDS[sp]}</UDN></device></root>")
            self.send_error(404)

        def do_POST(self):
            n = int(self.headers.get("Content-Length", 0))
            body = self.rfile.read(n).decode()
            m = re.search(r"service:(\w+):1#(\w+)", self.headers.get("SOAPACTION", ""))
            if not m:
                return self.send_error(400)
            service, action = m.groups()
            with lock:
                out = self.act(service, action, body)
            if out is None:
                return self.send_error(500)
            self.send(envelope(action, service, out))

        def act(self, service, action, body):
            room = me["room"]
            q = me["queue"]
            if action in ("Play", "Pause", "Next", "Previous"):
                log.write(f"ACTION {action}\n")
                if action == "Play":
                    me["playing"] = True
                elif action == "Pause":
                    me["playing"] = False
                elif action == "Next":
                    me["track"] = min(len(q), me["track"] + 1) if q else me["track"] + 1
                else:
                    me["track"] = max(1, me["track"] - 1)
                return ""
            if action == "SetGroupVolume":
                v = int(arg(body, "DesiredVolume"))
                log.write(f"ACTION SetGroupVolume {v}\n")
                for s in speakers.values():
                    if s["group"] == UUIDS[sp]:
                        s["volume"] = v
                return ""
            if action == "GetGroupVolume":
                return f"<CurrentVolume>{me['volume']}</CurrentVolume>"
            if action == "GetVolume":
                return f"<CurrentVolume>{me['volume']}</CurrentVolume>"
            if action == "SetVolume":
                me["volume"] = int(arg(body, "DesiredVolume"))
                log.write(f"ACTION SetVolume {room} {me['volume']}\n")
                return ""
            if action == "GetMute":
                return f"<CurrentMute>{int(me['muted'])}</CurrentMute>"
            if action == "SetMute":
                me["muted"] = arg(body, "DesiredMute") == "1"
                log.write(f"ACTION SetMute {room} {int(me['muted'])}\n")
                return ""
            if action == "GetGroupMute":
                return f"<CurrentMute>{int(me['gmute'])}</CurrentMute>"
            if action == "SetGroupMute":
                me["gmute"] = arg(body, "DesiredMute") == "1"
                log.write(f"ACTION SetGroupMute {int(me['gmute'])}\n")
                return ""
            if action == "GetZoneGroupState":
                groups = ""
                for c, cp in [(UUIDS[p], p) for p in speakers if speakers[p]["group"] == UUIDS[p]]:
                    members = "".join(
                        f'<ZoneGroupMember UUID="{UUIDS[p]}" Location="http://10.0.2.2:{p}/xml/device_description.xml" ZoneName="{speakers[p]["room"]}" SWGen="2"/>'
                        for p in speakers if speakers[p]["group"] == c
                    )
                    groups += f'<ZoneGroup Coordinator="{c}" ID="{c}:1">{members}</ZoneGroup>'
                zgs = f"<ZoneGroupState><ZoneGroups>{groups}</ZoneGroups></ZoneGroupState>"
                return f"<ZoneGroupState>{html.escape(zgs)}</ZoneGroupState>"
            if action == "GetTransportInfo":
                s = "PLAYING" if me["playing"] else ("PAUSED_PLAYBACK" if me["uri"] else "STOPPED")
                return f"<CurrentTransportState>{s}</CurrentTransportState><CurrentTransportStatus>OK</CurrentTransportStatus><CurrentSpeed>1</CurrentSpeed>"
            if action == "GetTransportSettings":
                return f"<PlayMode>{me['mode']}</PlayMode><RecQualityMode>NOT_IMPLEMENTED</RecQualityMode>"
            if action == "SetPlayMode":
                me["mode"] = arg(body, "NewPlayMode")
                log.write(f"ACTION SetPlayMode {me['mode']}\n")
                return ""
            if action == "GetMediaInfo":
                return f"<NrTracks>{len(q)}</NrTracks><CurrentURI>{esc(me['uri'])}</CurrentURI><CurrentURIMetaData></CurrentURIMetaData>"
            if action == "GetPositionInfo":
                on_queue = me["uri"].startswith("x-rincon-queue:")
                if on_queue and 1 <= me["track"] <= len(q):
                    t = q[me["track"] - 1]
                    didl = f'<DIDL-Lite {NS}><item><dc:title>{esc(t["title"])}</dc:title><dc:creator>{esc(t["artist"])}</dc:creator><upnp:album>{esc(t["album"])}</upnp:album><upnp:albumArtURI>{esc(t["art"])}</upnp:albumArtURI></item></DIDL-Lite>'
                    return f"<Track>{me['track']}</Track><TrackDuration>0:03:20</TrackDuration><TrackMetaData>{html.escape(didl)}</TrackMetaData><RelTime>0:00:42</RelTime>"
                if me["stream"]:
                    didl = f'<DIDL-Lite {NS}><item><dc:title>{esc(me["stream"])}</dc:title><r:streamContent>Stand-in DJ - Morning Show</r:streamContent></item></DIDL-Lite>'
                    return f"<Track>1</Track><TrackDuration>0:00:00</TrackDuration><TrackMetaData>{html.escape(didl)}</TrackMetaData><RelTime>0:01:05</RelTime>"
                return "<Track>0</Track><TrackDuration>0:00:00</TrackDuration><TrackMetaData></TrackMetaData><RelTime>0:00:00</RelTime>"
            if action == "Seek":
                unit, target = arg(body, "Unit"), arg(body, "Target")
                log.write(f"ACTION Seek {unit} {target}\n")
                if unit == "TRACK_NR":
                    me["track"] = int(target)
                return ""
            if action == "SetAVTransportURI":
                uri, md = arg(body, "CurrentURI"), arg(body, "CurrentURIMetaData")
                log.write(f"ACTION SetAVTransportURI {room} {uri}\n")
                if uri.startswith("x-rincon:"):
                    me["group"] = uri[9:]
                    me["playing"] = False
                    return ""
                me["uri"] = uri
                title = re.search(r"<dc:title>(.*?)</dc:title>", md)
                me["stream"] = None if uri.startswith("x-rincon-queue:") else (html.unescape(title.group(1)) if title else uri)
                return ""
            if action == "BecomeCoordinatorOfStandaloneGroup":
                log.write(f"ACTION BecomeCoordinatorOfStandaloneGroup {room}\n")
                me["group"] = UUIDS[sp]
                return ""
            if action == "AddURIToQueue":
                uri, md = arg(body, "EnqueuedURI"), arg(body, "EnqueuedURIMetaData")
                at, nxt = int(arg(body, "DesiredFirstTrackNumberEnqueued") or 0), arg(body, "EnqueueAsNext")
                new = tracks_for(uri, md)
                first = at if 1 <= at <= len(q) + 1 else len(q) + 1
                q[first - 1:first - 1] = new
                title = re.search(r"<dc:title>(.*?)</dc:title>", md)
                log.write(f"ACTION AddURIToQueue {room} {html.unescape(title.group(1)) if title else uri} at {at} next {nxt}\n")
                return f"<FirstTrackNumberEnqueued>{first}</FirstTrackNumberEnqueued><NumTracksAdded>{len(new)}</NumTracksAdded><NewQueueLength>{len(q)}</NewQueueLength>"
            if action == "RemoveTrackFromQueue":
                oid = arg(body, "ObjectID")
                log.write(f"ACTION RemoveTrackFromQueue {room} {oid}\n")
                i = int(oid.split("/")[-1])
                if 1 <= i <= len(q):
                    del q[i - 1]
                    if me["track"] > i:
                        me["track"] -= 1
                return ""
            if action == "RemoveAllTracksFromQueue":
                log.write(f"ACTION RemoveAllTracksFromQueue {room}\n")
                q.clear()
                me["track"] = 0
                return ""
            if action == "SaveQueue":
                t = arg(body, "Title")
                log.write(f"ACTION SaveQueue {room} {t}\n")
                playlists.append({"title": t, "tracks": [dict(x) for x in q]})
                return f"<AssignedObjectID>SQ:{len(playlists) - 1}</AssignedObjectID>"
            if action == "Browse":
                oid = arg(body, "ObjectID")
                kids = browse(sp, oid)
                start, count = int(arg(body, "StartingIndex") or 0), int(arg(body, "RequestedCount") or 100)
                page = kids[start:start + count]
                didl = f"<DIDL-Lite {NS}>{''.join(page)}</DIDL-Lite>"
                return f"<Result>{html.escape(didl)}</Result><NumberReturned>{len(page)}</NumberReturned><TotalMatches>{len(kids)}</TotalMatches><UpdateID>1</UpdateID>"
            return None

    return H


for p in speakers:
    s = http.server.ThreadingHTTPServer(("0.0.0.0", p), handler(p))
    threading.Thread(target=s.serve_forever, daemon=True).start()
threading.Event().wait()
