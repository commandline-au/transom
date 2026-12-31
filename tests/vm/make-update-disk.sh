#!/usr/bin/env bash
# Builds out/test-updates.img for tests/vm/update-ab.ini from the last built
# live image (run after tools/tb image live):
#   live-update/         the image as a signed update with a higher serial
#   live-update-broken/  signed too, with a higher serial still, but its root
#                        hash is wrong, so it can't start (rollback)
#   tampered/            live-update's manifest with its serial changed after
#                        signing (only the manifest: it is refused before any
#                        file is read)
# and out/test-updates-esp.img for tests/vm/update-esp.ini:
#   live-update-loader-broken/  a GRUB of its own and a wrong root hash
#   live-update-loader/         a GRUB of its own (tbuild update --new-loader)
# Run: tools/tb exec bash /src/tests/vm/make-update-disk.sh
set -euo pipefail
B=${TBUILD:-/work/target/release/tbuild}
rm -f /work/tmp/live-manifest.ini
xorriso -osirrox on -indev /work/out/transom-live.iso -extract /transom/manifest.ini /work/tmp/live-manifest.ini > /dev/null 2>&1
base=$(sed -n 's/^serial = //p' /work/tmp/live-manifest.ini)
[ -n "$base" ] || { echo "no serial in the live ISO's manifest"; exit 1; }
"$B" update live --serial=$((base + 100))
"$B" update live --broken --serial=$((base + 200))
T=/work/tmp/update-disk
rm -rf "$T"; mkdir -p "$T/tampered"
cp -al /work/out/live-update "$T/live-update"
cp -al /work/out/live-update-broken "$T/live-update-broken"
sed "s/^serial = .*/serial = $((base + 300))/" /work/out/live-update/manifest.ini > "$T/tampered/manifest.ini"
cp /work/out/live-update/manifest.sig "$T/tampered/"
rm -f /work/out/test-updates.img
# Sized from what it holds (two updates, each the size of the live image;
# 4G stopped being enough once the pack had the NVIDIA driver, R12), with a
# quarter spare for the file system.
size=$(( $(du -sm --count-links "$T" | cut -f1) * 5 / 4 + 64 ))
mke2fs -q -t ext4 -L UPDATES -E root_owner=0:0 -d "$T" /work/out/test-updates.img ${size}M
echo "test-updates.img: serials $((base + 100)) (good), $((base + 200)) (broken)"

"$B" update live --new-loader --broken --serial=$((base + 100))
"$B" update live --new-loader --serial=$((base + 200))
T=/work/tmp/update-esp-disk
rm -rf "$T"; mkdir -p "$T"
mv /work/out/live-update-loader-broken /work/out/live-update-loader "$T/"
rm -f /work/out/test-updates-esp.img
size=$(( $(du -sm --count-links "$T" | cut -f1) * 5 / 4 + 64 ))   # sized like test-updates.img above
mke2fs -q -t ext4 -L UPDATES -E root_owner=0:0 -d "$T" /work/out/test-updates-esp.img ${size}M
rm -rf "$T"
echo "test-updates-esp.img: serials $((base + 100)) (new GRUB, broken), $((base + 200)) (new GRUB)"
