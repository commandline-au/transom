#!/bin/sh
# rdp-check.sh OUT HOST:PORT USER PASSWORD WANT...: connects with
# transom-rdpshot until what it saw (written to OUT, the picture next to it)
# has every WANT, for a minute at most: the server starting, then the session
# drawing its first desktop (tests/vm/remote-desktop.ini). RDP_AT is the
# point whose colour it reports (640 450), RDP_SIZE the window's size,
# RDP_DO what to do first (transom-rdpshot's --do; then it is tried once).
out=$1 addr=$2 user=$3 pass=$4
shift 4
tries=20
[ -n "$RDP_DO" ] && tries=1
for i in $(seq $tries); do
  TRANSOM_RDPSHOT_PNG="${out%.txt}.png" ${RDPSHOT:-/work/target/release/transom-rdpshot} "$addr" "$user" "$pass" ${RDP_AT:-640 450} --size "${RDP_SIZE:-1280x800}" --do "$RDP_DO" > "$out" 2>&1
  ok=yes
  for want in "$@"; do grep -q -- "$want" "$out" || ok=no; done
  if [ $ok = yes ]; then cat "$out"; exit 0; fi
  [ "$tries" = 1 ] || sleep 3
done
cat "$out"
echo "rdp-check: not all of: $*"
exit 1
