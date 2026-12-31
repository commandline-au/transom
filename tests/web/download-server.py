#!/usr/bin/env python3
"""Downloads for tests/vm/jalousie-download.ini, run on the test host (the
VM reaches it at 10.0.2.2; Jalousie is told every host name is this
server, JALOUSIE_TEST_HOSTS). Each request and each finished file is
written to the log.

    /page        a page (light blue) of three big links, all x 100-500:
                 y 100-150  /slow.bin in a new tab (target=_blank)
                 y 200-250  /slow2.bin in this tab
                 y 300-350  /refused.bin in a new tab
    /other       a page of its own (peach), for a tab beside it
    /slow.bin, /slow2.bin, /refused.bin
                 8 MB downloads (Content-Disposition: attachment), sent
                 slowly (about 25 seconds), so things can happen meanwhile

    download-server.py PORT LOG
"""
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port = int(sys.argv[1])
log = open(sys.argv[2], "a", buffering=1)

SIZE = 8 * 1024 * 1024
CHUNK = 64 * 1024
# 128 chunks over about 25 seconds.
PAUSE = 0.2

PAGE = """<!doctype html><title>Downloads</title>
<style>
body { margin: 0; background: #b0d0f0; font: 20px sans-serif; }
a { position: absolute; left: 100px; width: 400px; height: 50px; display: block; background: #fff; color: #000; }
</style>
<a href="/slow.bin" target="_blank" style="top: 100px">slow.bin in a new tab</a>
<a href="/slow2.bin" style="top: 200px">slow2.bin here</a>
<a href="/refused.bin" target="_blank" style="top: 300px">refused.bin in a new tab</a>
"""

OTHER = """<!doctype html><title>Other</title>
<style>body { margin: 0; background: #f0d0b0; }</style>
"""


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def do_GET(self):
        path = self.path.partition("?")[0]
        log.write(f"GET {path}\n")
        if path in ("/page", "/other"):
            body = (PAGE if path == "/page" else OTHER).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if path in ("/slow.bin", "/slow2.bin", "/refused.bin"):
            name = path[1:]
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", f'attachment; filename="{name}"')
            self.send_header("Content-Length", str(SIZE))
            self.end_headers()
            sent = 0
            try:
                while sent < SIZE:
                    self.wfile.write(b"\x5a" * CHUNK)
                    sent += CHUNK
                    time.sleep(PAUSE)
                log.write(f"SENT {name} {sent}\n")
            except (BrokenPipeError, ConnectionResetError):
                log.write(f"STOPPED {name} after {sent}\n")
            return
        self.send_response(404)
        self.send_header("Content-Length", "0")
        self.end_headers()


ThreadingHTTPServer(("0.0.0.0", port), Handler).serve_forever()
