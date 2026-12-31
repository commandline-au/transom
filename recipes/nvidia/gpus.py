#!/usr/bin/env python3
"""Turns NVIDIA's supported-gpus.json (shipped in the driver) into gpus.txt,
the list Transom's start-up reads to choose a driver for each NVIDIA card
(transom-config's nvidia.rs; docs/hardware.md, "The NVIDIA driver").

One line per PCI device ID (subsystem variants share their device's line):

    <device id, 4 hex digits> <kind> <rtd3> <name>

kind:  open         Turing and newer: the open kernel modules (the
                    proprietary ones would also do; NVIDIA recommends open)
       open-only    Blackwell and newer: only the open kernel modules
       proprietary  Maxwell, Pascal, Volta: only the proprietary modules
       legacy-<branch>  not driven by this driver (an older legacy branch,
                    Kepler and before): nouveau
rtd3:  rtd3 when the card can be switched off at idle (runtime D3), else -
"""
import json
import sys


def kind(chip):
    features = set(chip.get("features", []))
    if "legacybranch" in chip:
        return "legacy-" + chip["legacybranch"]
    if "kernelopen" in features:
        return "open" if "gsp_proprietary_supported" in features else "open-only"
    return "proprietary"


def main():
    version, path = sys.argv[1], sys.argv[2]
    chips = json.load(open(path, encoding="utf-8"))["chips"]
    lines = {}
    for c in chips:
        dev = c["devid"].lower().removeprefix("0x").zfill(4)
        k = kind(c)
        rtd3 = "rtd3" if "runtimepm" in c.get("features", []) else "-"
        line = (k, rtd3, " ".join(c["name"].split()))
        if dev in lines:
            # Subsystem variants (a laptop maker's own name) share the device's
            # kind; a disagreement would make the choice ambiguous.
            if lines[dev][:2] != line[:2]:
                sys.exit(f"gpus.py: {dev} is listed with different kinds ({lines[dev][:2]} and {line[:2]})")
            continue
        lines[dev] = line
    print(f"# NVIDIA cards and how the {version} driver drives them, from NVIDIA's")
    print("# supported-gpus.json (beside this file). Written when the driver was built.")
    print("# <device id> <open|open-only|proprietary|legacy-BRANCH> <rtd3|-> <name>")
    for dev in sorted(lines):
        k, rtd3, name = lines[dev]
        print(f"{dev} {k} {rtd3} {name}")


main()
