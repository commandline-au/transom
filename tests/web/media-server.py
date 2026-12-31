#!/usr/bin/env python3
"""The camera and microphone test site, for tests/vm/jalousie-media.ini, run
on the test host (the VM reaches it at 10.0.2.2; Jalousie is told that every
host name is this server, JALOUSIE_TEST_HOSTS). The same pages over plain
http and over https (a certificate made here, for the .test names; under
JALOUSIE_TEST_HOSTS Jalousie accepts it for .test sites only). Every request
is written to the log as "scheme host path query".

    /media.html   tests/web/media.html: asks for the camera and microphone
                  (its query says what; the result is in its title)
    /perm.html    tests/web/perm.html: the Permissions API's camera and microphone states
    /frame.html   media.html from another site (?site=cam.test) in a frame
                  allowed the camera and microphone; the frame's result is
                  put in this page's title
    /ticker.html  a page counting seconds in its title (frozen or not)
    /share.html   tests/web/share.html: screen sharing (getDisplayMedia, a
                  click), its frames' middle pixel in its title
                  (tests/vm/jalousie-share.ini)

    media-server.py HTTP_PORT HTTPS_PORT LOG CERT_DIR
"""
import http.server
import os
import ssl
import subprocess
import sys
import threading

http_port, https_port = int(sys.argv[1]), int(sys.argv[2])
log = open(sys.argv[3], "a", buffering=1)
cert_dir = sys.argv[4]
here = os.path.dirname(os.path.abspath(__file__))

FRAME = """<!doctype html><html><head><meta charset="utf-8"><title>Frame page</title></head>
<body style="margin:0;background:#20a060;font:20px sans-serif">
<iframe id="f" allow="camera; microphone" style="position:fixed;left:0;top:0;width:100%;height:100%;border:0"></iframe>
<script>
const q = new URLSearchParams(location.search);
const f = document.getElementById("f");
f.src = location.protocol + "//" + (q.get("site") || "cam.test") + ":" + location.port + "/media.html" + "?" + (q.get("q") || "auto=1");
addEventListener("message", (e) => { document.title = "FRAME " + e.origin + " " + e.data; });
</script></body></html>"""

TICKER = """<!doctype html><title>tick 0</title><body style="margin:0;background:#c0a030">
<script>let n = 0; setInterval(() => { document.title = "tick " + (++n); }, 1000);</script></body>"""


class Handler(http.server.BaseHTTPRequestHandler):
    scheme = "http"

    def do_GET(self):
        host = (self.headers.get("Host") or "").split(":")[0]
        path, _, query = self.path.partition("?")
        log.write(f"{self.scheme} {host}{path} query={query}\n")
        kind = "text/html; charset=utf-8"
        if path == "/media.html":
            data = open(os.path.join(here, "media.html"), "rb").read()
        elif path == "/perm.html":
            data = open(os.path.join(here, "perm.html"), "rb").read()
        elif path == "/share.html":
            data = open(os.path.join(here, "share.html"), "rb").read()
        elif path == "/call.html":
            data = open(os.path.join(here, "call.html"), "rb").read()
        elif path == "/frame.html":
            data = FRAME.encode()
        elif path == "/ticker.html":
            data = TICKER.encode()
        else:
            data = b'<!doctype html><title>Media test site</title><body style="margin:0;background:#808080"></body>'
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


class Secure(Handler):
    scheme = "https"


os.makedirs(cert_dir, exist_ok=True)
cert, key = os.path.join(cert_dir, "cert.pem"), os.path.join(cert_dir, "key.pem")
if not os.path.exists(cert):
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", cert,
                    "-days", "3", "-subj", "/CN=media.test",
                    "-addext", "subjectAltName=DNS:media.test,DNS:cam.test,DNS:plain.test"],
                   check=True, capture_output=True)
plain = http.server.ThreadingHTTPServer(("127.0.0.1", http_port), Handler)
tls = http.server.ThreadingHTTPServer(("127.0.0.1", https_port), Secure)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
tls.socket = ctx.wrap_socket(tls.socket, server_side=True)
threading.Thread(target=plain.serve_forever, daemon=True).start()
tls.serve_forever()
