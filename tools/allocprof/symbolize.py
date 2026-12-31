#!/usr/bin/env python3
"""Turns allocprof snapshots in a serial log into named call stacks.

  symbolize.py SERIAL_LOG [FIRST_SNAP LAST_SNAP]

Prints the call stacks whose live bytes grew most between two snapshots
(default: the second and the last), with each frame named from the
unstripped builds under ~/transom-work/build (the symbol build of the
compositor in build/transom-compositor/obj-sym)."""
import os, re, subprocess, sys
from collections import defaultdict

WORK = os.path.expanduser("~/transom-work")
log = re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", open(sys.argv[1], errors="replace").read().replace("\r", ""))
block = log[log.rindex("PROFILE-START"):]

maps = []  # (start, end, offset, path)
for m in re.finditer(r"^([0-9a-f]+)-([0-9a-f]+) (\S+) ([0-9a-f]+) \S+ \d+ +(/\S+)$", block, re.M):
    if "x" in m.group(3):
        maps.append((int(m.group(1), 16), int(m.group(2), 16), int(m.group(4), 16), m.group(5)))

snaps = []
for part in block.split("SNAP ")[1:]:
    head, *lines = part.split("\n")
    sites = {}
    for l in lines:
        if not l.startswith("S "):
            continue
        nums, frames = l[2:].split("|", 1)
        live, count, allocs = map(int, nums.split())
        sites[tuple(frames.split())] = (live, count, allocs)
    snaps.append((head, sites))

first = int(sys.argv[2]) if len(sys.argv) > 2 else 2
last = int(sys.argv[3]) if len(sys.argv) > 3 else len(snaps)
a, b = snaps[first - 1], snaps[last - 1]
print("from:", a[0]); print("to:  ", b[0])

import functools
@functools.lru_cache(None)
def elf_for(path):
    base = os.path.basename(path)
    if base == "transom-compositor":
        return f"{WORK}/build/transom-compositor/obj-sym/release/transom-compositor"
    hits = subprocess.run(["find", f"{WORK}/build", "-path", "*/obj/*", "-name", base, "-type", "f"], capture_output=True, text=True).stdout.split()
    if not hits:
        hits = subprocess.run(["find", f"{WORK}/build", "-path", "*/out/*", "-name", base, "-type", "f"], capture_output=True, text=True).stdout.split()
    return hits[0] if hits else None

loads = {}
def to_vaddr(elf, off):
    if elf not in loads:
        out = subprocess.run(["readelf", "-lW", elf], capture_output=True, text=True).stdout
        loads[elf] = [(int(m.group(1), 16), int(m.group(2), 16), int(m.group(3), 16)) for m in re.finditer(r"LOAD\s+0x([0-9a-f]+) 0x([0-9a-f]+) 0x[0-9a-f]+ 0x([0-9a-f]+)", out)]
    for poff, pvaddr, fsz in loads[elf]:
        if poff <= off < poff + fsz:
            return off - poff + pvaddr
    return off

names = {}
def name(addr_hex):
    if addr_hex in names:
        return names[addr_hex]
    addr = int(addr_hex, 16)
    for start, end, off, path in maps:
        if start <= addr < end:
            elf = elf_for(path)
            fo = addr - start + off
            if not elf:
                n = f"{os.path.basename(path)}+0x{fo:x}"
            else:
                va = to_vaddr(elf, fo) - 1  # return address -> call site
                out = subprocess.run(["addr2line", "-f", "-C", "-e", elf, hex(va)], capture_output=True, text=True).stdout.split("\n")
                fn = out[0] if out and out[0] != "??" else f"+0x{va:x}"
                n = f"{fn}  [{os.path.basename(path)}]"
            names[addr_hex] = n
            return n
    names[addr_hex] = addr_hex
    return addr_hex

growth = []
for frames, (live, count, allocs) in b[1].items():
    l0, c0, a0 = a[1].get(frames, (0, 0, 0))
    growth.append((live - l0, count - c0, allocs - a0, live, frames))
growth.sort(reverse=True)
for dl, dc, da, live, frames in growth[:12]:
    if dl <= 0:
        break
    print(f"\n+{dl/1024:.0f} KB live ({dc:+d} blocks, {da} allocations since; {live/1024:.0f} KB now)")
    for f in frames[:12]:
        n = name(f)
        if "allocprof" in n:
            continue
        print("    ", n[:160])
