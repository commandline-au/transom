#!/usr/bin/env python3
"""Reads a soak run's samples (tools/soak.sh) and says what kept growing.

   tools/soak-report.py [--no-load] [--strict NAMES] TEST_FOLDER     (~/transom-work/tests/soak-server)

--no-load: a run with no load logs (tools/desktop-soak.sh); only the samples are judged.
--strict NAMES: programs (comma-separated, as ps names them: 15 characters at most) whose growth fails the run
like Transom's own (the capture soak: pipewire, wireplumber, xdg-desktop-por).

Each SOAK line in serial.log is one sample: memory totals, RAM folders, zombies, memory per program name (kB) and
open files per program name. The first quarter of the run is warm-up (caches filling) and is left out. For every
measure the rest is fitted with a straight line: a measure "grows" when the line rises by more than its allowance
over the run AND the last quarter's average is above the second quarter's (a steady rise, not one step). Growth
in Transom's own programs (transom-*, and init: transom-init) or in the system totals fails the run; growth elsewhere is listed as a
warning; when a system total grows, the programs that make up most of it are named, and one that came back when the
kernel's reclaimable caches were dropped at the end of the run (the SOAK-DROPPED sample) is shown as cache instead. The load's summary (load.log,
web.log) is shown too; a load with too many errors fails the run, and so does one whose last quarter ran at less than
half the second quarter's speed (a server that keeps getting slower).
"""
import re, sys, pathlib

argv = sys.argv[1:]
strict = set()
if "--strict" in argv:
    i = argv.index("--strict")
    strict = {n for n in argv[i + 1].split(",") if n}
    del argv[i:i + 2]
args = [a for a in argv if a != "--no-load"]
no_load = "--no-load" in argv
folder = pathlib.Path(args[0])
text = (folder / "serial.log").read_text(errors="replace")
samples = []
for line in re.findall(r"SOAK up=[0-9].*", text):
    line = re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]", "", line)
    try:
        head, rss, fds = (line.split("|") + ["", ""])[:3]
        s = {"up": float(re.search(r"up=([\d.]+)", head).group(1))}
        for k, v in re.findall(r"(\w[\w/]*)=(\d+)", head):
            if k != "up":
                s[k] = int(v)
        for k, v in re.findall(r"(\S+)=(\d+)", rss.replace("rss", "", 1)):
            s["rss:" + k] = int(v)
        for k, v in re.findall(r"(\S+)=(\d+)", fds.replace("fds", "", 1)):
            s["fds:" + k] = int(v)
        samples.append(s)
    except (AttributeError, ValueError):
        pass

def allowance(key, base):
    """How much a measure may rise over the run before it counts as growth."""
    if key == "avail":
        return None                      # falls, handled below
    if key.startswith("rss:"):
        return max(8 * 1024, base * 0.10)       # kB: 8 MB or 10 %
    if key.startswith("fds:"):
        return max(10, base * 0.20)
    if key.startswith("tmpfs"):
        return 4 * 1024                  # kB
    if key in ("zombies", "procs"):
        return 5
    return max(16 * 1024, base * 0.10)   # anon, shmem, kernel caches (kB)

def fit(xs, ys):
    n = len(xs); mx = sum(xs) / n; my = sum(ys) / n
    sxx = sum((x - mx) ** 2 for x in xs)
    return 0.0 if sxx == 0 else sum((x - mx) * (y - my) for x, y in zip(xs, ys)) / sxx

print(f"soak report: {len(samples)} samples", end="")
if len(samples) < 8:
    print(" - too few to judge (a run needs at least 8)")
    sys.exit(1)
span_h = (samples[-1]["up"] - samples[0]["up"]) / 3600
print(f" over {span_h:.1f} h")
rest = samples[len(samples) // 4:]
q = max(1, len(rest) // 3)
fails, warns = [], []
rises = {}
starts = {}
keys = sorted({k for s in rest for k in s if k != "up"})
for key in keys:
    pts = [(s["up"], s[key]) for s in rest if key in s]
    if len(pts) < len(rest) * 0.8:
        continue                          # a program that came and went
    xs = [p[0] for p in pts]; ys = [p[1] for p in pts]
    rise = fit(xs, ys) * (xs[-1] - xs[0])
    early = sum(ys[:q]) / q; late = sum(ys[-q:]) / q
    if key == "avail":
        allow = max(50 * 1024, ys[0] * 0.05)
        grew = -rise > allow and late < early
        shown = -rise
    else:
        allow = allowance(key, ys[0])
        grew = rise > allow and late > early
        shown = rise
    starts[key] = (ys[0], allow)
    if grew:
        unit = "" if key.startswith("fds:") or key in ("zombies", "procs") else " kB"
        what = f"{key}: {'fell' if key == 'avail' else 'rose'} {shown:,.0f}{unit} over the run (from {ys[0]:,}{unit}, allowance {allow:,.0f})"
        name = key.split(":", 1)[-1]
        own = ":" not in key or name.startswith("transom") or name == "init" or name in strict
        (fails if own else warns).append(what)
        rises[key] = shown

# a system total that grew: say which programs' growth makes up most of it
for i, f in enumerate(fails):
    key = f.split(":", 1)[0]
    if key in ("anon", "avail") and rises.get(key, 0) > 0:
        progs = sorted(((v, k[4:]) for k, v in rises.items() if k.startswith("rss:") and v > 0), reverse=True)
        if progs and progs[0][0] >= rises[key] * 0.5:
            fails[i] += " - mostly " + ", ".join(f"{k} (+{v:,.0f} kB)" for v, k in progs[:3])

# the last sample, taken after the kernel's reclaimable caches were dropped: a system total that grew but came back
# when they were dropped was cache, not growth
dropped = {k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", (re.findall(r"SOAK-DROPPED (avail=\d.*)", text) or [""])[-1])}
cache = []
for f in list(fails):
    key = f.split(":", 1)[0]
    if key in ("sreclaim", "sunreclaim", "avail") and key in dropped and key in starts:     # what dropping caches frees
        start, allow = starts[key]
        back = dropped[key] >= start - allow if key == "avail" else dropped[key] <= start + allow
        if back:
            fails.remove(f)
            cache.append(f"{f.split(' - ')[0]}; with the kernel's caches dropped at the end: {dropped[key]:,} kB, so cache, not growth")
for f in fails:
    print("GROWS  " + f)
for c in cache:
    print("cache  " + c)
for w in warns:
    print("warn   " + w)
slabs = re.findall(r"SLAB (\S+) (\d+)", re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]", "", text))
if slabs:
    print("kernel caches at the end: " + ", ".join(f"{n} {int(k) // 1024} MB" for n, k in slabs[::-1][:5]))
first, last = samples[0], samples[-1]
print(f"memory available: {first.get('avail', 0) // 1024} MB at the start, {last.get('avail', 0) // 1024} MB at the end")
top = sorted(((v, k[4:]) for k, v in last.items() if k.startswith("rss:")), reverse=True)[:8]
print("biggest at the end: " + ", ".join(f"{k} {v // 1024} MB" for v, k in top))

load_bad = False
for name in () if no_load else ("load.log", "web.log"):
    p = folder / name
    if p.exists():
        lines = [l for l in p.read_text(errors="replace").splitlines() if l.strip()]
        print(f"{name}: {lines[-1] if lines else '(empty)'}")
        if name == "load.log" and not any(l.startswith("LOAD-DONE") for l in lines):
            load_bad = True
        m = re.search(r"LOAD-DONE ok=(\d+) err=(\d+)", "\n".join(lines))
        if m and int(m.group(2)) > max(20, int(m.group(1)) // 50):
            load_bad = True
    else:
        print(f"{name}: missing")
        load_bad = True
# a server that slows down: the load's requests in the last quarter against the second
p = folder / "load.log"
if p.exists():
    prog = [(int(a), int(b)) for a, b in re.findall(r"LOAD t=(\d+)s-left ok=(\d+)", p.read_text(errors="replace"))]
    if len(prog) >= 8:
        n = len(prog); q2 = prog[n // 4:n // 2]; q4 = prog[3 * n // 4:]
        rate = lambda pts: (pts[-1][1] - pts[0][1]) / max(1, pts[0][0] - pts[-1][0]) * 3600
        r2, r4 = rate(q2), rate(q4)
        print(f"load speed: {r2:,.0f} requests an hour in the second quarter, {r4:,.0f} in the last")
        if r4 < r2 / 2:
            print("SLOWER the load ran at less than half its earlier speed: something keeps getting slower")
            load_bad = True
if load_bad:
    print("the load didn't finish cleanly or kept slowing down (see load.log)")
ok = not fails and not load_bad
print("SOAK-PASSED" if ok else "SOAK-FAILED")
sys.exit(0 if ok else 1)
