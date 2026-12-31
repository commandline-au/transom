#!/usr/bin/env python3
"""An update on a web server with a bad line, for tests/vm/update-web.ini: the
files of a folder `tbuild update` made, under /update/SERIAL/ with the manifest
beside (as tools/publish-update puts them), every connection broken off after
so many megabytes. Each request is logged with where in the file it starts.

    update-server.py PORT FOLDER LOG MEGABYTES
"""
import http.server
import os
import re
import sys

port, folder, log, most = int(sys.argv[1]), sys.argv[2], open(sys.argv[3], "a", buffering=1), int(sys.argv[4]) << 20
serial = re.search(r"^serial = (\d+)$", open(folder + "/manifest.ini").read(), re.M).group(1)


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path.rsplit("/", 1)[-1]
        place = "/update/" if name.startswith("manifest.") else f"/update/{serial}/"
        file = os.path.join(folder, name)
        m = re.match(r"bytes=(\d+)-", self.headers.get("Range") or "")
        start = int(m.group(1)) if m else 0
        if self.path != place + name or not os.path.isfile(file):
            log.write(f"none {self.path}\n")
            return self.send_error(404)
        size = os.path.getsize(file)
        log.write(f"{name} from={start} of={size}\n")
        self.send_response(206 if m else 200)
        if m:
            self.send_header("Content-Range", f"bytes {start}-{size - 1}/{size}")
        self.send_header("Content-Length", str(size - start))
        self.end_headers()
        left = min(most, size - start)
        with open(file, "rb") as f:
            f.seek(start)
            while left > 0 and (data := f.read(min(1 << 20, left))):
                self.wfile.write(data)
                left -= len(data)
        self.close_connection = True

    def log_message(self, *args):
        pass


http.server.ThreadingHTTPServer(("", port), Handler).serve_forever()
