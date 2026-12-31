#!/usr/bin/env bash
# Builds the disk a profiling test attaches as disk2 (see docs/testing.md,
# "Heap profiling the compositor"): allocprof.so, the wrapper, and a symbol
# build of the compositor made from the image's own build folder.
#   tools/tb exec bash /src/tools/allocprof/make-disk.sh
set -euo pipefail
OUT=/work/debug/allocprof
mkdir -p "$OUT/disk"
gcc -O2 -Wall -fPIC -shared -fno-omit-frame-pointer -ftls-model=initial-exec \
    -o "$OUT/disk/allocprof.so" /src/tools/allocprof/allocprof.c -lpthread
install -m755 /src/tools/allocprof/wrap.sh "$OUT/disk/wrap.sh"
cp /work/build/transom-compositor/obj-sym/release/transom-compositor "$OUT/disk/"
rm -f "$OUT/prof-disk.img"
truncate -s 64M "$OUT/prof-disk.img"
mkfs.ext4 -q -L allocprof -d "$OUT/disk" "$OUT/prof-disk.img"
echo "$OUT/prof-disk.img"
