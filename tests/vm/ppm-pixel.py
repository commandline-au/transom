#!/usr/bin/env python3
"""ppm-pixel.py FILE X Y [!]#rrggbb: checks a pixel of a binary PPM screendump (a test's `qmp screendump` of a
second display device, which the `pixel` step can't read), each channel within 12, as `pixel` does; with !, that
it is anything but that colour. Exits 1 (saying what it found) otherwise."""
import sys

path, x, y, want = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
data = open(path, "rb").read()
fields, pos = [], 0
while len(fields) < 4:
    while data[pos:pos + 1].isspace():
        pos += 1
    if data[pos:pos + 1] == b"#":
        pos = data.index(b"\n", pos)
        continue
    end = pos
    while not data[end:end + 1].isspace():
        end += 1
    fields.append(data[pos:end])
    pos = end
pos += 1
w, h = int(fields[1]), int(fields[2])
if fields[0] != b"P6" or not (0 <= x < w and 0 <= y < h):
    sys.exit(f"{path}: not a P6 PPM, or {x},{y} outside {w}x{h}")
i = pos + (y * w + x) * 3
got = tuple(data[i:i + 3])
neg = want.startswith("!")
rgb = tuple(int(want.lstrip("!#")[k:k + 2], 16) for k in (0, 2, 4))
same = all(abs(a - b) <= 12 for a, b in zip(got, rgb))
shown = "#%02x%02x%02x" % got
print(f"PPM-PIXEL {x} {y} {shown}")
sys.exit(0 if same != neg else f"pixel {x},{y} of {path} was {shown}, wanted {want}")
