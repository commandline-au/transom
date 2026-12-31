#!/bin/sh
# Outside the bottle (tests/vm/bottle-audio.ini): with probe.sh's clients
# still connected, what PipeWire gave them. Prints a word per finding.
V=$1
# The screen share's node (screencast-probe's, outside the bottle).
SV=$2
pw-cli ls Client > /tmp/clients.txt
C=$(awk '$1=="id"{id=$2+0} /application.name = "bottle-probe"/{print id; exit}' /tmp/clients.txt)
[ -n "$C" ] && echo "PROBE-CLIENT-$C" || { echo PROBE-CLIENT-MISSING; exit 1; }
awk -v c="$C" '$1=="id"{on=($2+0==c)} on && /pipewire.access = /{gsub(/"/,"",$3); print "ACCESS-" $3}' /tmp/clients.txt
pw-cli gp "$C" > /tmp/perms.txt 2>&1
sleep 1
grep -q "^ *$V: -----" /tmp/perms.txt && echo CAMERA-HIDDEN || echo CAMERA-VISIBLE
grep -q "^ *$SV: -----" /tmp/perms.txt && echo SHARE-HIDDEN || echo SHARE-VISIBLE
grep -q "^ *default: r-x--" /tmp/perms.txt && echo DEFAULT-RX || echo DEFAULT-OTHER
# No link from the camera to anything the bottle made.
pw-cli ls Link > /tmp/links.txt
if awk -v v="$V" '/link.output.node = /{gsub(/"/,"",$3); if ($3+0==v) f=1} END{exit !f}' /tmp/links.txt; then echo CAMERA-LINKED; else echo CAMERA-NOT-LINKED; fi
# The share's only link is to screencast-probe's stream, none to the
# bottle's recordings that asked for it by serial and by node id.
echo "SHARE-LINKS-$(awk -v v="$SV" '/link.output.node = /{gsub(/"/,"",$3); if ($3+0==v) n++} END{print n+0}' /tmp/links.txt)"
