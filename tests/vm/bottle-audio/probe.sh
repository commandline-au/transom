#!/bin/sh
# Run inside a bottle (tests/vm/bottle-audio.ini), as a Linux program a
# Windows program starts: what the bottle's sound connection reaches.
# Its first argument is the folder with vivid.txt (the camera node's id and
# serial, written outside the bottle); each finding is written as a word to
# result.txt there (a Linux program's output doesn't reach Wine's console).
d=$1
exec > "$d/result.txt" 2>&1 < /dev/null
# Starts a client left running for the checks outside, with no descriptor
# inherited from Wine (the caller's output among them) held open by it.
keep() {
    (for fd in $(ls /proc/self/fd); do [ "$fd" -gt 2 ] && eval "exec $fd>&-"; done 2>/dev/null; exec timeout 120 "$@") > /dev/null 2>&1 < /dev/null &
}
read -r V S < "$d/vivid.txt"
# A screen share running outside (screencast-probe through the portal):
# its node's id and serial.
read -r SV SS < "$d/share.txt"
[ -e "$XDG_RUNTIME_DIR/pipewire-0" ] && echo PW-SOCKET-THERE || echo PW-SOCKET-ABSENT
[ -e "$XDG_RUNTIME_DIR/pipewire-0-manager" ] && echo PW-MANAGER-THERE || echo PW-MANAGER-ABSENT
if pw-cli ls Node > "$d/pw-nodes.txt" 2>&1 && grep -q 'id ' "$d/pw-nodes.txt"; then echo PW-CONNECTED; else echo PW-REFUSED; fi
pactl info > /dev/null 2>&1 && echo PULSE-WORKS || echo PULSE-FAILED
pactl list short sources > "$d/sources.txt" 2>&1
grep -qi vivid "$d/sources.txt" && echo CAMERA-IN-SOUND-LIST || echo CAMERA-NOT-LISTED
grep -q transom-screencast "$d/sources.txt" && echo SHARE-IN-SOUND-LIST || echo SHARE-NOT-LISTED
if pactl load-module module-null-sink sink_name=from-bottle > /dev/null 2>&1; then echo MODULE-LOADED; else echo MODULE-REFUSED; fi
# A client naming its own access, and asking to record from the camera by
# its node id and serial; it stays connected for the checks outside.
keep env PULSE_PROP="application.name='bottle-probe' pipewire.client.access='unrestricted' pipewire.access='unrestricted'" pactl subscribe
keep parecord --raw --property=application.name=bottle-target-object --property=target.object="$S" /dev/null
keep parecord --raw --property=application.name=bottle-node-target --property=node.target="$V" /dev/null
keep parecord --raw --property=application.name=bottle-share-target --property=target.object="$SS" /dev/null
keep parecord --raw --property=application.name=bottle-share-node --property=node.target="$SV" /dev/null
sleep 2
echo PROBE-DONE
