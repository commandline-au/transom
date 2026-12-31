#!/bin/sh
# Runs Transom's own smbclient (from the built samba package) on the test
# host, for tests/vm/role-files.ini: smbclient.sh //127.0.0.1/Public -p 4445 -N -c 'ls'
set -e
D=/work/tmp/smbclient
P=$(ls /work/pkgs/samba/samba-[0-9]*.tar.zst | head -n 1)
if [ ! -x "$D/usr/bin/smbclient" ] || [ "$P" -nt "$D/.stamp" ]; then
    rm -rf "$D"; mkdir -p "$D/state"
    tar --zstd -xf "$P" -C "$D"
    for q in /work/pkgs/popt/popt-[0-9]*.tar.zst; do tar --zstd -xf "$q" -C "$D"; done
    touch "$D/.stamp"
fi
exec env LD_LIBRARY_PATH="$D/usr/lib:$D/usr/lib/samba" "$D/usr/bin/smbclient" --configfile=/dev/null \
    --option="cache directory=$D/state" --option="lock directory=$D/state" --option="state directory=$D/state" \
    --option="private dir=$D/state" "$@"
