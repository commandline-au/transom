#!/usr/bin/env python3
"""A small news site with ads and trackers, for tests/vm/jalousie-shield.ini,
run on the test host (the VM reaches it at 10.0.2.2; Jalousie is told that
every host name is this server, JALOUSIE_TEST_HOSTS). Every request is
written to the log with its host, path, query and Sec-GPC header, so the
test can tell what the shield let through.

    http://news.test/            the page: a story, which its own script
                                 turns green (the page still works); an
                                 ad script and an analytics script from
                                 the real ad and tracker hosts the lists
                                 name; a box with a class the lists hide
                                 everywhere (ad-slot), red; a link with
                                 tracking parameters
    http://news.test/app.js      the page's own script
    http://news.test/story.html  where the link goes
    anything else                a script that paints the ad box red if it
                                 runs (an ad that got through)

    shield-server.py PORT LOG
"""
import http.server
import sys

port = int(sys.argv[1])
log = open(sys.argv[2], "a", buffering=1)

PAGE = """<!doctype html><html><head><meta charset="utf-8"><title>News</title>
<style>body{margin:0;font:16px sans-serif;background:#fff}
#story{height:200px;background:#c0c0c0;padding:10px}
.ad-slot{height:200px;background:#e03030}
#ad{height:150px;background:#ffffff}</style></head><body>
<div id="story">Today's story. <a id="go" href="http://news.test/story.html?utm_source=mail&amp;id=7&amp;fbclid=abc123" style="display:block;height:170px;font-size:40px">Read on</a></div>
<div class="ad-slot">An advertisement</div>
<div id="ad"></div>
<script src="http://news.test/app.js"></script>
<script async src="http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js"></script>
<script async src="http://www.google-analytics.com/analytics.js"></script>
</body></html>"""

APP = "document.getElementById('story').style.background = '#30b050';"
AD = "var a = document.getElementById('ad'); if (a) a.style.background = '#e03030';"
STORY = '<!doctype html><title>Story</title><body style="margin:0;background:#3060d0;color:#fff">The rest of the story</body>'


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        host = (self.headers.get("Host") or "").split(":")[0]
        path, _, query = self.path.partition("?")
        log.write(f"{host}{path} query={query} gpc={self.headers.get('Sec-GPC') or 'none'}\n")
        if host == "news.test" and path == "/":
            body, kind = PAGE, "text/html"
        elif host == "news.test" and path == "/app.js":
            body, kind = APP, "text/javascript"
        elif host == "news.test" and path == "/story.html":
            body, kind = STORY, "text/html"
        else:
            body, kind = AD, "text/javascript"
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind + "; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
