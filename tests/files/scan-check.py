#!/usr/bin/env python3
"""Checks a scan the VM saved (tests/vm/scan.ini), on the test host.

    scan-check.py png FILE      an 8-bit PNG (greyscale or RGB): the test
                                scanner's page (escl-scanner.py), a black
                                band across its top quarter and white below
    scan-check.py pdf FILE N    a PDF of N pages, each one picture (JPEG)
                                of a plausible size
    scan-check.py bmp FILE      a Windows bitmap (what a TWAIN program got),
                                with the same page as the PNG

Prints what it found; exits 1 if it isn't so.
"""
import re
import struct
import sys
import zlib


def png_pixels(data):
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos, idat, head = 8, b"", None
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            head = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    w, h, depth, ctype, _, _, interlace = head
    assert depth == 8 and interlace == 0 and ctype in (0, 2, 4, 6), f"unexpected PNG kind {head}"
    bpp = {0: 1, 2: 3, 4: 2, 6: 4}[ctype]
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev = [], bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + b) & 255
            elif f == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    # Brightness per pixel (the first channel is enough for these pages).
    return w, h, [[r[x * bpp] for x in range(w)] for r in rows]


def check_png(path):
    w, h, px = png_pixels(open(path, "rb").read())
    top = [v for row in px[: h // 5] for v in row]
    bottom = [v for row in px[h - h // 10:] for v in row]
    dark_top = sum(1 for v in top if v < 60) / max(1, len(top))
    light_bottom = sum(1 for v in bottom if v > 200) / max(1, len(bottom))
    print(f"PNG {w}x{h}: dark top {dark_top:.2f}, light bottom {light_bottom:.2f}")
    return w > 50 and h > 50 and dark_top > 0.9 and light_bottom > 0.9


def check_bmp(path):
    data = open(path, "rb").read()
    assert data[:2] == b"BM", "not a BMP"
    off = struct.unpack("<I", data[10:14])[0]
    w, h, _, bits = struct.unpack("<iiHH", data[18:30])
    stride = ((w * bits + 31) // 32) * 4
    bpp = bits // 8
    rows = []
    for y in range(abs(h)):
        # Bottom-up unless the height is negative.
        r = (abs(h) - 1 - y) if h > 0 else y
        line = data[off + r * stride: off + r * stride + w * max(1, bpp)]
        # With a palette (8 bits), grey levels are the index here.
        rows.append([line[x * max(1, bpp) + (2 if bpp >= 3 else 0)] for x in range(w)])
    hh = abs(h)
    top = [v for row in rows[: hh // 5] for v in row]
    bottom = [v for row in rows[hh - hh // 10:] for v in row]
    dark_top = sum(1 for v in top if v < 60) / max(1, len(top))
    light_bottom = sum(1 for v in bottom if v > 200) / max(1, len(bottom))
    print(f"BMP {w}x{hh} {bits} bits: dark top {dark_top:.2f}, light bottom {light_bottom:.2f}")
    return w > 50 and hh > 50 and dark_top > 0.9 and light_bottom > 0.9


def check_pdf(path, pages):
    data = open(path, "rb").read()
    found = len(re.findall(rb"/Type /Page[^s]", data))
    images = re.findall(rb"/Subtype /Image /Width (\d+) /Height (\d+) /ColorSpace /(\w+) /BitsPerComponent 8 /Filter /DCTDecode /Length (\d+)", data)
    print(f"PDF {data[:8]!r}: {found} pages, pictures {[(int(w), int(h), c.decode(), int(n)) for w, h, c, n in images]}")
    return data.startswith(b"%PDF-") and found == pages and len(images) == pages and all(int(w) > 50 and int(h) > 50 and int(n) > 500 for w, h, _, n in images)


kind, path = sys.argv[1], sys.argv[2]
ok = check_png(path) if kind == "png" else check_bmp(path) if kind == "bmp" else check_pdf(path, int(sys.argv[3]))
print("OK" if ok else "NOT OK")
sys.exit(0 if ok else 1)
