#!/usr/bin/env bash
# Desktop soak run (docs/testing.md, "Soak runs"): the live desktop kept busy
# for HOURS, failing if anything keeps growing (the ninth update's
# compositor leak grew only while windows redrew).
#
#   tools/desktop-soak.sh [HOURS] [capture]
#                                      HOURS defaults to 1; 24 before a release
#
# With "capture" (docs/screen-sharing.md, "Tests"), the whole screen is
# also shared all along: a screen-sharing app (transom-desktop
# screencast-probe, which asks the portal as Chromium does) is started,
# the test's keys choose Screen 1 on the compositor's picker, and it reads
# the PipeWire stream for the whole run (frames come from the Task Manager
# and Vulkan windows and the churn); the compositor, transom-portal and
# PipeWire must stay flat, and the stream must still be running at the end.
#
# In the VM (the live disc, with the Windows test programs' disk): Task
# Manager stays open (it redraws every second), a Vulkan window presents
# frames all the time through XWayland (as a game does), and every two
# minutes a Windows program draws with Direct3D 11 for 20 s in a bottle
# (Wine, DXVK), and Notepad and File Explorer open and close: windows come
# and go all run long; the screens stay on and the VM awake ([power]
# screen_off_after and sleep_after = never). A sampler prints the same SOAK
# lines as tools/soak.sh (memory per program, open files, RAM folders, kernel
# caches, zombies). At the end the kernel's biggest caches are listed and its
# reclaimable caches dropped (SOAK-DROPPED), from an administrator shell.
# tools/soak-report.py
# --no-load reads the samples afterwards.
#
# SOAK_ISO and SOAK_DISK (paths under $TRANSOM_WORK, default
# out/transom-live.iso and out/test-win.img) and SOAK_NAME (default
# soak-desktop: the test's ini in debug/ and its results in tests/) let a
# long run use its own copies of the disc and the disk, so a build or
# tests/vm/make-test-images.sh meanwhile can't change them under the VM,
# and keep its own results.
set -euo pipefail
HOURS="${1:-1}"
CAPTURE="${2:-}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${TRANSOM_WORK:-$HOME/transom-work}"
SECS=$(python3 -c "print(int(float('$HOURS') * 3600))")
EVERY=$(( SECS / 100 > 60 ? SECS / 100 : 60 ))
ISO="${SOAK_ISO:-out/transom-live.iso}"
DISK="${SOAK_DISK:-out/test-win.img}"
NAME="${SOAK_NAME:-soak-desktop}"
[ -s "$WORK/$ISO" ] || { echo "no live ISO at $WORK/$ISO (tools/tb image live)"; exit 1; }
[ -s "$WORK/$DISK" ] || { echo "no test-win.img at $WORK/$DISK (tests/vm/make-test-images.sh)"; exit 1; }

# The same sample line as tools/soak.sh (as the live user: other users'
# open files aren't counted).
SAMPLER="n=0; while :; do n=\$((n+1)); \
a=\$(awk '/^MemAvailable:/{a=\$2} /^Shmem:/{s=\$2} /^SUnreclaim:/{u=\$2} /^SReclaimable:/{r=\$2} /^AnonPages:/{p=\$2} END{printf \"avail=%d anon=%d shmem=%d sunreclaim=%d sreclaim=%d\",a,p,s,u,r}' /proc/meminfo); \
t=\$(df -k --output=used,target /run /tmp /dev/shm \$XDG_RUNTIME_DIR 2>/dev/null | awk 'NR>1{printf \"tmpfs%s=%d \",\$2,\$1}'); \
r=\$(ps -eo rss=,comm= | awk '{m[\$2]+=\$1} END{for(k in m) if(m[k]>2048) printf \"%s=%d \",k,m[k]}'); \
f=\$(for p in /proc/[0-9]*; do echo \"\$(cat \$p/comm 2>/dev/null | tr -d ' ') \$(ls \$p/fd 2>/dev/null | wc -l)\"; done | awk '{m[\$1]+=\$2} END{for(k in m) if(m[k]>20) printf \"%s=%d \",k,m[k]}'); \
z=\$(grep -l '^State:.Z' /proc/[0-9]*/status 2>/dev/null | wc -l); \
echo \"SOAK up=\$(cut -d' ' -f1 /proc/uptime) \$a \$t zombies=\$z procs=\$(ls -d /proc/[0-9]* | wc -l) | rss \$r| fds \$f\"; \
sleep $EVERY; done"

# Windows come and go: Direct3D in a bottle for 20 s (wintest closes its
# window by itself), Notepad and File Explorer for a few seconds each. pkill
# -x matches the kernel's 15-character name: transom-explore, not
# transom-explorer (which matched nothing, so Explorer windows piled up).
CHURN="while :; do transom-bottle run Wintest d3d11 3070d0 > /dev/null 2>&1; \
(transom-notepad > /dev/null 2>&1 &); sleep 5; pkill -x transom-notepad; \
(transom-explorer 'This PC' > /dev/null 2>&1 &); sleep 5; pkill -x transom-explore; \
sleep 90; done"

# Screen sharing for the whole run ("capture"): the probe asks the portal,
# the picker comes up, Tab chooses Screen 1 (after the half second it
# ignores keys), Enter shares; at the end the share must still run.
CAPTURE_START=""
CAPTURE_END=""
if [ "$CAPTURE" = capture ]; then
  CAPTURE_START="9a = send (transom-desktop screencast-probe --seconds $(( SECS + 900 )) --every $EVERY > /tmp/cast.log 2>&1 &); "'for i in $(seq 20); do grep -q PROBE-ASKING /tmp/cast.log && break; sleep 1; done; sleep 2; echo PICKER-'"''"'UP\n'"
9b = expect PICKER-UP
9c = screenshot picker
9d = key tab
9e = key ret
9f = send "'for i in $(seq 30); do grep -q PROBE-STARTED /tmp/cast.log && break; sleep 1; done; sleep 5; tail -n 1 /tmp/cast.log; grep -c PROBE-STARTED /tmp/cast.log | sed s/^/CAST-/\n'"
9g = expect CAST-1
"
  # Frames must keep arriving, not only the stream stay up: the probe's
  # count (a line every sample) must have grown between its last two
  # lines, and CAST-STALLS counts the samples, after the first, where it
  # didn't (the screen redraws every second, so there should be none).
  CAPTURE_END='19a = send tail -n 2 /tmp/cast.log; grep -q PROBE-ENDED /tmp/cast.log || echo CAST-'"''"'ALIVE\n
19b = expect CAST-ALIVE
19c = send awk -F"[= ]" '"'"'/^PROBE frames=/{n++; if (n>2 && $3<=prev) s++; prev2=prev; prev=$3} END{print "CAST-STALLS", s+0, "lines", n; if (prev>prev2) print "CAST-""FLOWING", prev-prev2}'"'"' /tmp/cast.log\n
19d = expect CAST-FLOWING
'
fi

cat > "$WORK/debug/$NAME.ini" <<EOF
; made by tools/desktop-soak.sh ($HOURS h; not a regression test)
[vm]
firmware = bios
memory = 3G
cpus = 2
cdrom = \${work}/$ISO
disk = \${work}/$DISK
display = std
timeout = $(( SECS + 900 ))s
fail_on = Kernel panic, BUG:, Oops:, blocked for more than, soft lockup, rcu_preempt detected stalls

[steps]
1 = expect Transom is ready
2 = send for i in \$(seq 240); do grep -qs '^export DISPLAY=' "\$XDG_RUNTIME_DIR/transom-session.env" && break; sleep 1; done; . "\$XDG_RUNTIME_DIR/transom-session.env"; sleep 3; echo "SESSION""-UP"\n
3 = expect SESSION-UP
4 = send mkdir -p ~/Wintest && cp /data/tests/wintest.exe ~/Wintest/ && transom-bottle install ~/Wintest\n
5 = expect Press Enter to approve
6 = send \n
7 = expect Wintest is installed
; Nobody touches the VM: without this the screens go off after 10 minutes
; (nothing is drawn) and it sleeps after 30 (the first runs went silent).
7a = send transom admin config change set power sleep_after never set power screen_off_after never && echo AWAKE''-SET\n
7b = expect Press Enter to approve
7c = send \n
7d = expect AWAKE-SET
; R16: widgets on the desktop all run long (a clock with seconds, the system
; monitor, a note and a weather widget, which has no internet here and
; keeps asking every two minutes); the shell is started again to read them.
7e = send mkdir -p ~/Settings; printf '[widget.1]\\nkind = clock\\nx = 40\\ny = 40\\nseconds = yes\\nface = station\\n\\n[widget.2]\\nkind = sysmon\\nx = 40\\ny = 300\\n\\n[widget.3]\\nkind = note\\nx = 400\\ny = 40\\nfile = Soak.txt\\n\\n[widget.4]\\nkind = weather\\nx = 400\\ny = 300\\nplace = Melbourne\\nlat = -37.81\\nlon = 144.96\\nzone = Australia/Melbourne\\n' > ~/Settings/widgets.ini; pkill -x transom-shell; for i in \$(seq 30); do sleep 1; pgrep -x transom-shell > /dev/null && break; done; sleep 5; echo WIDGETS-''UP\n
7f = expect WIDGETS-UP
8 = send (transom-taskmgr > /dev/null 2>&1 &); (/data/tests/vk-colour '#20a060' > /tmp/vk.log 2>&1 &); for i in \$(seq 60); do grep -q presenting /tmp/vk.log && break; sleep 1; done; echo "BUSY-\$(grep -c presenting /tmp/vk.log)"\n
9 = expect BUSY-1
${CAPTURE_START}10 = wait 5s
11 = screenshot start
12 = send ($CHURN) > /dev/null 2>&1 &\n
13 = send ($SAMPLER) &\n
14 = send sleep $SECS; echo SOAK-''END\n
15 = expect SOAK-END
16 = screenshot end
17 = send kill %2 %1; pgrep -x transom-taskmgr > /dev/null && echo TASKMGR-''ALIVE; pgrep -x vk-colour > /dev/null && echo VULKAN-''ALIVE\n
18 = expect TASKMGR-ALIVE
19 = expect VULKAN-ALIVE
${CAPTURE_END}20 = send transom admin shell\n
21 = expect Press Enter to approve
22 = send \n
23 = expect Administrator shell
24 = send awk 'NR>2{print "SLAB", \$1, int(\$3*\$4/1024)}' /proc/slabinfo | sort -k3 -n | tail -8; sync; echo 2 > /proc/sys/vm/drop_caches; sleep 3; awk '/^MemAvailable:/{a=\$2} /^SUnreclaim:/{u=\$2} /^SReclaimable:/{r=\$2} /^AnonPages:/{p=\$2} END{print "SOAK-DROPPED avail="a, "anon="p, "sunreclaim="u, "sreclaim="r}' /proc/meminfo; echo SOAK-''STOPPED\n
25 = expect SOAK-STOPPED
26 = send exit\n
27 = expect administrator shell closed
28 = send poweroff\n
29 = poweroff
EOF

# With capture, the sharing stack outside Transom's own programs must stay
# flat too (PipeWire, WirePlumber, xdg-desktop-portal: growth there fails
# the run instead of being a warning).
STRICT=()
[ "$CAPTURE" = capture ] && STRICT=(--strict pipewire,wireplumber,xdg-desktop-por)
echo "desktop soak run: $HOURS h, a sample every $EVERY s (serial log: $WORK/tests/$NAME/serial.log)"
status=0
"$REPO/tools/tb" test "/work/debug/$NAME.ini" || status=$?
python3 "$REPO/tools/soak-report.py" --no-load "${STRICT[@]}" "$WORK/tests/$NAME" || status=$?
exit $status
