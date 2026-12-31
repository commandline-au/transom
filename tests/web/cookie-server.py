#!/usr/bin/env python3
"""A small web site for tests/vm/jalousie-sessions.ini, run on the test host
(the VM reaches it at 10.0.2.2). /set gives the browser a cookie; every
request is written to the log with the cookies it carried ("none" if none),
so the test can tell which requests were sent without them.

    cookie-server.py PORT LOG
"""
import http.server
import sys

port = int(sys.argv[1])
log = open(sys.argv[2], "a", buffering=1)


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        log.write(f"{path} cookie={self.headers.get('Cookie') or 'none'} query={self.path.partition('?')[2]}\n")
        title = {"/set": "Cookie set", "/page": "Test page", "/search": "Test search"}.get(path, "Test site")
        body = f'<!doctype html><title>{title}</title><body style="margin:0;background:#a050c0;color:#fff">{title}</body>'.encode()
        self.send_response(200)
        if path == "/set":
            self.send_header("Set-Cookie", "probe=1; Max-Age=3600; Path=/")
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
