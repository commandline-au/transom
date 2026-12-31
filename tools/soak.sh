#!/usr/bin/env bash
# Soak run (docs/testing.md, "Soak runs"): runs the StepHub appliance (an
# installed Transom server with StepHub, docs/images.md)
# for HOURS under load and fails if anything keeps growing.
#
#   tools/soak.sh HOURS APPLIANCE_DIR      24-72 hours before a release
#
# The appliance's disk is used through a throwaway overlay (it stays as built).
# In the VM: the web role is switched on as well where the image has it, and a sampler prints memory
# per program, open files, RAM folders, kernel caches and zombies to the serial
# console every few minutes; the web role is restarted every hour (the service
# manager's restarts). From the build container: StepHub's first administrator
# is made (tests/files/stephub-check.py), then tests/files/stephub-load.py runs
# programs, SQL, PROC PYTHON and sign-ins for the whole run, and a loop asks
# the web role for pages. At the end the kernel's biggest caches (SLAB lines, kB) are shown, its reclaimable caches are
# dropped and one more sample taken (SOAK-DROPPED). tools/soak-report.py reads the samples afterwards.
set -euo pipefail
HOURS="${1:-1}"
APP="${2:?the folder with the StepHub-....vhdx}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${TRANSOM_WORK:-$HOME/transom-work}"
SECS=$(python3 -c "print(int(float('$HOURS') * 3600))")
# about 100 samples a run, never more often than once a minute
EVERY=$(( SECS / 100 > 60 ? SECS / 100 : 60 ))
RESTART=$(( 3600 / EVERY > 0 ? 3600 / EVERY : 1 ))

VHDX=$(ls "$APP"/StepHub-*.vhdx | tail -1)
PW=soak-run-pass      # chosen at the first start, below

# the appliance as a qcow2 base, made again when the appliance is newer
BASE="$WORK/debug/soak-base.qcow2"
if [ ! -s "$BASE" ] || [ "$VHDX" -nt "$BASE" ]; then
    echo "making the soak base from $(basename "$VHDX") ..."
    cp "$VHDX" "$WORK/debug/soak-base.vhdx"
    "$REPO/tools/tb" exec sh -c "qemu-img convert -O qcow2 /work/debug/soak-base.vhdx /work/debug/soak-base.qcow2 && chown $(id -u):$(id -g) /work/debug/soak-base.qcow2"
    rm -f "$WORK/debug/soak-base.vhdx"
fi

SAMPLER="n=0; while :; do n=\$((n+1)); \
a=\$(awk '/^MemAvailable:/{a=\$2} /^Shmem:/{s=\$2} /^SUnreclaim:/{u=\$2} /^SReclaimable:/{r=\$2} /^AnonPages:/{p=\$2} END{printf \"avail=%d anon=%d shmem=%d sunreclaim=%d sreclaim=%d\",a,p,s,u,r}' /proc/meminfo); \
t=\$(df -k --output=used,target /run /tmp /var /dev/shm 2>/dev/null | awk 'NR>1{printf \"tmpfs%s=%d \",\$2,\$1}'); \
r=\$(ps -eo rss=,comm= | awk '{m[\$2]+=\$1} END{for(k in m) if(m[k]>2048) printf \"%s=%d \",k,m[k]}'); \
f=\$(for p in /proc/[0-9]*; do echo \"\$(cat \$p/comm 2>/dev/null | tr -d ' ') \$(ls \$p/fd 2>/dev/null | wc -l)\"; done | awk '{m[\$1]+=\$2} END{for(k in m) if(m[k]>20) printf \"%s=%d \",k,m[k]}'); \
z=\$(grep -l '^State:.Z' /proc/[0-9]*/status 2>/dev/null | wc -l); \
echo \"SOAK up=\$(cut -d' ' -f1 /proc/uptime) \$a \$t zombies=\$z procs=\$(ls -d /proc/[0-9]* | wc -l) | rss \$r| fds \$f\"; \
[ \$((n % $RESTART)) -eq 0 ] && [ -x /usr/bin/caddy ] && transom service restart web > /dev/null; sleep $EVERY; done"

cat > "$WORK/debug/soak-server.ini" <<EOF
; made by tools/soak.sh ($HOURS h; not a regression test)
[vm]
firmware = bios
memory = 3G
cpus = 2
cpu = Nehalem
disk = /work/debug/soak-base.qcow2
network = user
forward = tcp:18642:8642, tcp:18080:80
timeout = $(( SECS + 900 ))s
fail_on = Kernel panic, BUG:, Oops:

[steps]
0a = expect New password:
0b = send $PW\n
0c = expect New password again:
0d = send $PW\n
0e = expect The password is set
1 = expect sign-in:
2 = send admin\n
3 = expect Password:
4 = send $PW\n
5 = expect Signed in as admin (administrator)
6 = send transom admin shell\n
7 = expect Password for admin:
8 = send $PW\n
9 = expect Administrator shell
10 = send for i in \$(seq 60); do ip -4 -o addr | grep -q 10.0.2 && break; sleep 1; done; [ ! -x /usr/bin/caddy ] || { transom admin config set startup web yes && transom service restart generate > /dev/null && transom service restart firewall > /dev/null && transom service start web > /dev/null; }; for i in \$(seq 120); do curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8642/signin | grep -q 200 && break; sleep 1; done; echo SOAK-UP-\$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8642/signin)\n
11 = expect SOAK-UP-200
12 = run python3 /src/tests/files/stephub-check.py 127.0.0.1 18642
13 = run nohup python3 /src/tests/files/stephub-load.py 127.0.0.1 18642 $SECS > \${out}/load.log 2>&1 < /dev/null &
14 = run nohup sh -c 'end=\$((\$(date +%s) + $SECS)); n=0; while [ \$(date +%s) -lt \$end ]; do curl -s -o /dev/null http://127.0.0.1:18080/ && n=\$((n+1)); sleep 0.2; done; echo WEB-REQUESTS \$n' > \${out}/web.log 2>&1 < /dev/null &
15 = send ($SAMPLER) &\n
16 = send sleep $SECS; echo SOAK-''END\n
17 = expect SOAK-END
18 = send kill %1; awk 'NR>2{print "SLAB", \$1, int(\$3*\$4/1024)}' /proc/slabinfo | sort -k3 -n | tail -8; sync; echo 2 > /proc/sys/vm/drop_caches; sleep 3; awk '/^MemAvailable:/{a=\$2} /^SUnreclaim:/{u=\$2} /^SReclaimable:/{r=\$2} /^AnonPages:/{p=\$2} END{print "SOAK-DROPPED avail="a, "anon="p, "sunreclaim="u, "sreclaim="r}' /proc/meminfo; transom service list | grep --color=never -E 'stephub|web' | sed 's/^/SVC /'; echo SOAK-''STOPPED\n
19 = expect SOAK-STOPPED
20 = send exit\n
21 = expect administrator shell closed
22 = send poweroff\n
23 = poweroff
EOF

echo "soak run: $HOURS h, a sample every $EVERY s (serial log: $WORK/tests/soak-server/serial.log)"
status=0
"$REPO/tools/tb" test /work/debug/soak-server.ini || status=$?
sleep 5   # the load finishes its last request
python3 "$REPO/tools/soak-report.py" "$WORK/tests/soak-server" || status=$?
exit $status
