#!/usr/bin/env python3
"""Small sites with cookies, for tests/vm/jalousie-cookies.ini, run on the
test host (the VM reaches it at 10.0.2.2; Jalousie is told that every host
name is this server, JALOUSIE_TEST_HOSTS). Every request is written to the
log as "host path cookie=... query=...", so the test can tell which sites'
cookies were kept.

    /set        gives the browser a cookie (probe=1) for this host
    /page       a page (green if it carried the cookie, red if not)
    /framed     a page with c.test/set in a frame (a third-party cookie)
    /login      a sign-in form (a password box), sent to /signed-in
    /signed-in  gives a cookie (session=1)
    /consent    a consent box in OneTrust's markup, with "Reject all":
                the page asks for /consent-choice?reject when it is chosen
    /app        a page with a web app manifest (/manifest.json, named "Mail",
                with an orange icon, /icon.png), and a link to b.test (lower
                half) for installing it as an app
    /setup.exe  a download that is a Windows program (not a working one)
    /signin     a sign-in form for the password vault: big name and password
                boxes at fixed places (name at y 100-150, password at y
                200-250, the button at y 300-350, all x 100-500), sent to
                /welcome
    /signup     the same with a new password and its repeat (autocomplete
                new-password, y 200-250 and 260-310; the button at 360-410)
    /welcome    a blue page (the query, name and password, is in the log)
    /search     a search engine's page (tests/vm/jalousie-new-tab-keys.ini):
                a search box (x 100-500, y 20-70; sent to /search?q=...),
                and links to t.test: an ordinary one (y 120-170), one with
                target=_blank (y 200-250) and a button that window.open()s
                one (y 280-330); the page is yellow
    /find       words for the find bar (tests/vm/jalousie-find.ini), chosen
                so that a word typed with its first letters lost is found
                a different number of times: kestrel once (estrel 3 times,
                strel 7), plover twice (lover 6 times, over 14)
    /flatpak/make-repo.sh   tests/flatpak/make-repo.sh (tests/vm/flatpak.ini)
    /flatpak/appstream.xml.gz  the test app's AppStream entry, gzipped (Transom
                            has no gzip): what the Software app searches

    site-server.py PORT LOG
"""
import http.server
import struct
import sys
import zlib

port = int(sys.argv[1])
log = open(sys.argv[2], "a", buffering=1)

CONSENT = """<!doctype html><html><head><meta charset="utf-8"><title>Consent</title>
<style>body{margin:0;background:#ffffff;font:16px sans-serif}
#onetrust-banner-sdk{position:fixed;left:0;right:0;bottom:0;height:300px;background:#e03030;color:#fff;padding:20px}</style></head>
<body><div id="content" style="height:200px;background:#3060d0">The site</div>
<div id="onetrust-consent-sdk"><div id="onetrust-banner-sdk" role="dialog">We use cookies.
<button id="onetrust-accept-btn-handler">Accept all</button>
<button id="onetrust-reject-all-handler">Reject all</button></div></div>
<script>
document.getElementById('onetrust-reject-all-handler').onclick = () => {
  fetch('/consent-choice?reject');
  document.getElementById('onetrust-banner-sdk').style.display = 'none';
};
document.getElementById('onetrust-accept-btn-handler').onclick = () => {
  fetch('/consent-choice?accept');
  document.getElementById('onetrust-banner-sdk').style.display = 'none';
};
</script></body></html>"""

LOGIN = """<!doctype html><html><head><meta charset="utf-8"><title>Sign in</title></head>
<body style="margin:0;background:#f0f0f0;font:24px sans-serif;padding:20px">
<form action="/signed-in" method="get"><input id="user" name="user" value="robin">
<input id="pw" name="pw" type="password" style="font-size:24px"><button>Sign in</button></form></body></html>"""


BOX = "position:absolute;left:100px;width:400px;height:50px;font-size:24px;box-sizing:border-box"
SIGNIN = f"""<!doctype html><html><head><meta charset="utf-8"><title>Sign in</title></head>
<body style="margin:0;background:#ffffff"><form action="/welcome" method="get">
<input id="user" name="user" autocomplete="username" style="{BOX};top:100px">
<input id="pw" name="pw" type="password" autocomplete="current-password" style="{BOX};top:200px">
<button style="{BOX};top:300px">Sign in</button></form></body></html>"""

SIGNUP = f"""<!doctype html><html><head><meta charset="utf-8"><title>Sign up</title></head>
<body style="margin:0;background:#ffffff"><form action="/welcome" method="get">
<input id="user" name="user" autocomplete="username" style="{BOX};top:100px">
<input id="pw" name="pw" type="password" autocomplete="new-password" style="{BOX};top:200px">
<input id="pw2" name="pw2" type="password" autocomplete="new-password" style="{BOX};top:260px">
<button style="{BOX};top:360px">Sign up</button></form></body></html>"""

APP = """<!doctype html><html><head><meta charset="utf-8"><title>Inbox (3) - Test Mail</title>
<link rel="manifest" href="/manifest.json"></head>
<body style="margin:0;background:#2080a0;color:#fff;font:24px sans-serif">
<div style="height:50vh">The mail</div>
<a href="http://b.test/page" style="display:block;height:50vh;background:#20a060;color:#fff">To another site</a>
</body></html>"""

# A page with no manifest, giving its icons as Word's and Excel's pages do:
# an SVG, PNGs of several sizes (the largest, 144 pixels, blue) and an ICO.
DOC = """<!doctype html><html><head><meta charset="utf-8"><title>Docs</title>
<link rel="icon" type="image/svg+xml" href="/doc-16.svg">
<link rel="icon" type="image/png" sizes="144x144" href="/doc-144.png">
<link rel="icon" type="image/png" sizes="48x48" href="/doc-48.png">
<link rel="icon" type="image/png" sizes="16x16" href="/doc-16.png">
<link rel="icon" type="image/x-icon" href="/doc.ico"></head>
<body style="margin:0;background:#6040a0;color:#fff;font:24px sans-serif">The documents</body></html>"""

MANIFEST = '{"name": "Test Mail", "short_name": "Mail", "start_url": "/app", "display": "standalone", "icons": [{"src": "/icon.png", "sizes": "192x192", "type": "image/png"}]}'


SEARCH = f"""<!doctype html><html><head><meta charset="utf-8"><title>Search</title></head>
<body style="margin:0;background:#e0c020;font:24px sans-serif"><form action="/search" method="get">
<input id="q" name="q" style="{BOX};top:20px"></form>
<a id="plain" href="http://t.test/plain" style="{BOX};top:120px;display:block;background:#fff">A result</a>
<a id="blank" href="http://t.test/blank" target="_blank" style="{BOX};top:200px;display:block;background:#fff">A result (new tab)</a>
<button id="js" onclick="window.open('http://t.test/js')" style="{BOX};top:280px">window.open</button>
</body></html>"""


def png(size, rgb):
    """A PNG of one colour."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    row = b"\x00" + bytes(rgb) * size
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(row * size)) + chunk(b"IEND", b"")


def page(title, colour):
    return f'<!doctype html><title>{title}</title><body style="margin:0;background:{colour};color:#fff">{title}</body>'


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        host = (self.headers.get("Host") or "").split(":")[0]
        path, _, query = self.path.partition("?")
        cookie = self.headers.get("Cookie") or "none"
        log.write(f"{host}{path} cookie={cookie} query={query}\n")
        headers = []
        if path == "/set":
            body = page("Cookie set", "#a050c0")
            headers.append(("Set-Cookie", "probe=1; Max-Age=3600; Path=/"))
        elif path == "/page":
            body = page("Has the cookie" if "probe=1" in cookie else "No cookie", "#30b050" if "probe=1" in cookie else "#e03030")
        elif path == "/framed":
            body = '<!doctype html><title>Framed</title><body style="margin:0"><iframe src="http://c.test/set" style="width:600px;height:200px"></iframe></body>'
        elif path == "/login":
            body = LOGIN
        elif path == "/signed-in":
            body = page("Signed in", "#3060d0")
            headers.append(("Set-Cookie", "session=1; Max-Age=3600; Path=/"))
        elif path == "/signin":
            body = SIGNIN
        elif path == "/signup":
            body = SIGNUP
        elif path == "/search":
            body = SEARCH
        elif path == "/welcome":
            body = page("Welcome", "#3060d0")
        elif path == "/consent":
            body = CONSENT
        elif path == "/app":
            body = APP
        elif path == "/doc":
            body = DOC
        elif path == "/find":
            words = ["kestrel"] + ["estrel"] * 2 + ["strel"] * 4 + ["plover"] * 2 + ["lover"] * 4 + ["over"] * 8
            body = '<!doctype html><title>Find</title><body style="margin:0;background:#e03030;color:#fff;font:24px sans-serif">' + " ".join(words) + "</body>"
        else:
            body = page("Test site", "#808080")
        kind = "text/html; charset=utf-8"
        if path == "/manifest.json":
            body, kind = MANIFEST, "application/manifest+json"
        data = body.encode()
        if path == "/icon.png":
            data, kind = png(192, (0xE0, 0x80, 0x20)), "image/png"
        # /doc's icons: only the 144-pixel one is blue; a picture of one's
        # own for an app's icon (tests/vm/jalousie-app-icons.ini) is green.
        sizes = {"/doc-144.png": (144, (0x20, 0x60, 0xD0)), "/doc-48.png": (48, (0xD0, 0x20, 0x20)), "/doc-16.png": (16, (0xD0, 0x20, 0x20)), "/picture.png": (64, (0x20, 0xC0, 0x40))}
        if path in sizes:
            data, kind = png(*sizes[path]), "image/png"
        if path == "/flatpak/make-repo.sh":
            # tests/flatpak/make-repo.sh, for tests/vm/flatpak.ini.
            import os
            here = os.path.dirname(os.path.abspath(__file__))
            data, kind = open(os.path.join(here, "..", "flatpak", "make-repo.sh"), "rb").read(), "text/x-shellscript"
        if path == "/flatpak/appstream.xml.gz":
            import gzip
            xml = (b'<?xml version="1.0" encoding="UTF-8"?>\n<components version="0.8" origin="flatpak">'
                   b'<component type="desktop-application"><id>org.transom.Hello</id><name>Hello Test</name>'
                   b'<summary>Says hello from a Flatpak sandbox</summary>'
                   b'<bundle type="flatpak">app/org.transom.Hello/x86_64/test</bundle></component></components>\n')
            data, kind = gzip.compress(xml, mtime=0), "application/gzip"
        if path == "/setup.exe":
            data, kind = b"MZ" + bytes(510), "application/x-msdownload"
            headers.append(("Content-Disposition", "attachment; filename=setup.exe"))
        self.send_response(200)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
