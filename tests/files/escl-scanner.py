#!/usr/bin/env python3
"""A pretend network scanner speaking eSCL (AirScan), for tests/vm/scan.ini,
run on the test host (the VM reaches it at 10.0.2.2; the VM announces it
on its own mDNS, as a real scanner announces itself). It has a glass
(platen) and a document feeder holding PAGES pages, refilled for every
scan; colour and greyscale; it sends PNG. As real scanners do (the
maintainer's Canon: its glass goes to 1200 dpi, its feeder to 600), the
feeder offers other resolutions than the glass: the glass 75, 100, 150,
200, 300 and 600 dpi, the feeder 75, 150 and 300; a scan asking a source
for a resolution it doesn't have is refused (400).

Every page is a known picture: white, with a black band across the top
quarter and a red (grey, in greyscale) block whose height grows with the
page number, so a page that arrives blank or out of order shows.

    /eSCL/ScannerCapabilities    what it can do
    /eSCL/ScannerStatus          idle; the feeder loaded
    POST /eSCL/ScanJobs          a scan (the settings logged): 201 + Location
    /eSCL/ScanJobs/N/NextDocument  the next page; 404 when there are no more
    DELETE /eSCL/ScanJobs/N      the end of a scan
    PUT /upload/NAME             a file from the VM, kept in OUT/NAME (the test
                                 checks scanned files here)
    PUT /fail-next               the next scan is refused (400), as a scanner
                                 that went wrong (the Scan app logs it)

Every request is logged as "METHOD PATH" (scan settings after it).

    escl-scanner.py PORT LOG OUT [PAGES]
"""
import http.server
import os
import re
import struct
import sys
import zlib

port = int(sys.argv[1])
log = open(sys.argv[2], "a", buffering=1)
out = sys.argv[3]
pages_in_feeder = int(sys.argv[4]) if len(sys.argv) > 4 else 3
os.makedirs(out, exist_ok=True)

GLASS_DPI = (75, 100, 150, 200, 300, 600)
FEEDER_DPI = (75, 150, 300)


# Sizes in 1/300 inch: the glass A4 (2480 x 3508 at 300 dpi), the feeder
# US Legal (2550 x 4200), as the Canon TS9500 series' are.
def caps_source(resolutions, width, height):
    return f"""<scan:MinWidth>16</scan:MinWidth><scan:MaxWidth>{width}</scan:MaxWidth>
<scan:MinHeight>16</scan:MinHeight><scan:MaxHeight>{height}</scan:MaxHeight>
<scan:MaxScanRegions>1</scan:MaxScanRegions>
<scan:SettingProfiles><scan:SettingProfile>
<scan:ColorModes><scan:ColorMode>RGB24</scan:ColorMode><scan:ColorMode>Grayscale8</scan:ColorMode></scan:ColorModes>
<scan:DocumentFormats><pwg:DocumentFormat>image/png</pwg:DocumentFormat><scan:DocumentFormatExt>image/png</scan:DocumentFormatExt></scan:DocumentFormats>
<scan:SupportedResolutions><scan:DiscreteResolutions>""" + "".join(
    f"<scan:DiscreteResolution><scan:XResolution>{r}</scan:XResolution><scan:YResolution>{r}</scan:YResolution></scan:DiscreteResolution>"
    for r in resolutions) + """</scan:DiscreteResolutions></scan:SupportedResolutions>
</scan:SettingProfile></scan:SettingProfiles>
<scan:SupportedIntents><scan:Intent>Document</scan:Intent><scan:Intent>Photo</scan:Intent><scan:Intent>Preview</scan:Intent></scan:SupportedIntents>"""

CAPS = f"""<?xml version="1.0" encoding="UTF-8"?>
<scan:ScannerCapabilities xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
<pwg:Version>2.63</pwg:Version>
<pwg:MakeAndModel>Transom Test Scanner</pwg:MakeAndModel>
<pwg:SerialNumber>T-0001</pwg:SerialNumber>
<scan:UUID>4509a320-00a0-008f-00b6-002507510eca</scan:UUID>
<scan:Platen><scan:PlatenInputCaps>{caps_source(GLASS_DPI, 2480, 3508)}</scan:PlatenInputCaps></scan:Platen>
<scan:Adf><scan:AdfSimplexInputCaps>{caps_source(FEEDER_DPI, 2550, 4200)}</scan:AdfSimplexInputCaps>
<scan:FeederCapacity>20</scan:FeederCapacity><scan:AdfOptions><scan:AdfOption>DetectPaperLoaded</scan:AdfOption></scan:AdfOptions></scan:Adf>
</scan:ScannerCapabilities>"""

STATUS = """<?xml version="1.0" encoding="UTF-8"?>
<scan:ScannerStatus xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
<pwg:Version>2.63</pwg:Version><pwg:State>Idle</pwg:State><scan:AdfState>ScannerAdfLoaded</scan:AdfState>
</scan:ScannerStatus>"""


def png(width, height, page, grey):
    """The page's picture, as a PNG (8-bit RGB or greyscale)."""
    band = height // 4
    block = min(height - 1, band + (page * height) // 8)
    rows = []
    for y in range(height):
        if y < band:
            row = (b"\x00" if grey else b"\x00\x00\x00") * width
        elif y < block:
            left = width // 2
            red = b"\x55" if grey else b"\xd0\x20\x20"
            white = b"\xff" if grey else b"\xff\xff\xff"
            row = red * left + white * (width - left)
        else:
            row = (b"\xff" if grey else b"\xff\xff\xff") * width
        rows.append(b"\x00" + row)
    raw = zlib.compress(b"".join(rows), 6)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
    head = struct.pack(">IIBBBBB", width, height, 8, 0 if grey else 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", raw) + chunk(b"IEND", b"")


jobs = {}
next_job = [1]
fail_next = [False]


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def send(self, code, body=b"", kind="text/xml", extra=None):
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        log.write(f"GET {self.path}\n")
        if self.path.endswith("/ScannerCapabilities"):
            return self.send(200, CAPS.encode())
        if self.path.endswith("/ScannerStatus"):
            return self.send(200, STATUS.encode())
        m = re.match(r"^/eSCL/ScanJobs/(\d+)/NextDocument$", self.path)
        if m and int(m.group(1)) in jobs:
            job = jobs[int(m.group(1))]
            if job["left"] <= 0:
                log.write(f"no more pages in job {m.group(1)}\n")
                return self.send(404, b"")
            job["left"] -= 1
            job["sent"] += 1
            w = max(1, job["width"] * job["res"] // 300)
            h = max(1, job["height"] * job["res"] // 300)
            log.write(f"page {job['sent']} of job {m.group(1)}: {w}x{h} {'grey' if job['grey'] else 'colour'}\n")
            return self.send(200, png(w, h, job["sent"], job["grey"]), "image/png")
        self.send(404, b"")

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode("utf-8", "replace")
        if not self.path.endswith("/ScanJobs"):
            return self.send(404, b"")
        val = lambda tag, default: (re.search(rf"<[^>]*{tag}>([^<]*)<", body) or [None, default])[1]
        source = val("InputSource", "Platen")
        job = {
            "res": int(val("XResolution", "300")),
            "width": int(val("Width", "2480")),
            "height": int(val("Height", "3508")),
            "grey": val("ColorMode", "RGB24") != "RGB24",
            "left": pages_in_feeder if source == "Feeder" else 1,
            "sent": 0,
        }
        offered = FEEDER_DPI if source == "Feeder" else GLASS_DPI
        if fail_next[0] or job["res"] not in offered:
            log.write(f"POST {self.path} refused: source={source} res={job['res']}{' (failing on purpose)' if fail_next[0] else ' not offered'}\n")
            fail_next[0] = False
            return self.send(400, b"")
        n = next_job[0]
        next_job[0] += 1
        jobs[n] = job
        log.write(f"POST {self.path} job={n} source={source} res={job['res']} mode={val('ColorMode', '?')} region={job['width']}x{job['height']} left={val('XOffset', '0')}\n")
        host = self.headers.get("Host", f"10.0.2.2:{port}")
        self.send(201, b"", extra={"Location": f"http://{host}/eSCL/ScanJobs/{n}"})

    def do_DELETE(self):
        log.write(f"DELETE {self.path}\n")
        self.send(200, b"")

    def do_PUT(self):
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path == "/fail-next":
            fail_next[0] = True
            log.write("PUT /fail-next\n")
            return self.send(200, b"")
        m = re.match(r"^/upload/([A-Za-z0-9._-]+)$", self.path)
        if not m:
            return self.send(404, b"")
        with open(os.path.join(out, m.group(1)), "wb") as f:
            f.write(data)
        log.write(f"PUT {self.path} {len(data)} bytes\n")
        self.send(201, b"")


http.server.ThreadingHTTPServer(("0.0.0.0", port), Handler).serve_forever()
