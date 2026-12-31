#!/usr/bin/env python3
"""Marks an NTFS volume image dirty, as a crash or a drive pulled out while
in use leaves it (tests/vm/drives-ntfs-dirty.ini).

The flag is bit 0 of VOLUME_INFORMATION (attribute 0x70) in MFT record 3
($Volume). It is set in the MFT and in its mirror.
Run: python3 ntfs-dirty.py IMAGE
"""
import struct
import sys


def mark(f, mft_lcn, cluster, rec_size):
    off = mft_lcn * cluster + 3 * rec_size
    f.seek(off)
    rec = bytearray(f.read(rec_size))
    assert rec[:4] == b"FILE", "MFT record 3 isn't a FILE record"
    a = struct.unpack_from("<H", rec, 0x14)[0]
    while True:
        kind, length = struct.unpack_from("<II", rec, a)
        if kind == 0xFFFFFFFF:
            raise SystemExit("no VOLUME_INFORMATION in $Volume")
        if kind == 0x70:
            assert rec[a + 8] == 0, "VOLUME_INFORMATION isn't resident"
            value = a + struct.unpack_from("<H", rec, a + 0x14)[0]
            flags_at = value + 10
            # The last two bytes of each 512-byte stride hold the update
            # sequence number, not data: the flags mustn't be there.
            assert flags_at % 512 < 510, "flags under an update sequence number"
            flags = struct.unpack_from("<H", rec, flags_at)[0]
            struct.pack_into("<H", rec, flags_at, flags | 1)
            f.seek(off)
            f.write(rec)
            return
        a += length


with open(sys.argv[1], "r+b") as f:
    boot = f.read(512)
    sector = struct.unpack_from("<H", boot, 0x0B)[0]
    cluster = sector * boot[0x0D]
    mft, mirror = struct.unpack_from("<QQ", boot, 0x30)
    per = struct.unpack_from("<b", boot, 0x40)[0]
    rec_size = 1 << -per if per < 0 else per * cluster
    mark(f, mft, cluster, rec_size)
    mark(f, mirror, cluster, rec_size)
