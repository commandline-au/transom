#!/bin/sh
# rdp-takeover.sh OUT HOST:PORT USER PASSWORD: a first connection stays open
# (a laptop that slept); the same person connects again and gets their
# desktop at once, and the first one ends.
out=$1 addr=$2 user=$3 pass=$4
shot=${RDPSHOT:-/work/target/release/transom-rdpshot}
begun=$(date +%s)
(timeout 40 "$shot" "$addr" "$user" "$pass" --do 'wait 30' > "$out.first" 2>&1; date +%s > "$out.left") &
sleep 6
RDP_SIZE=1600x900 sh "$(dirname "$0")/rdp-check.sh" "$out" "$addr" "$user" "$pass" 'RDP-FRAME 1600x900' 'colours=[0-9][0-9][0-9]' || exit 1
wait
took=$(($(cat "$out.left") - begun))
echo "the first connection ended after $took s"
[ "$took" -lt 20 ]
