#!/usr/bin/env bash
# The simulated USB printers of tests/vm/usb-printer.ini: OpenPrinting's
# mfp-virtual (go-mfp, models read from real machines), which offers its
# printer over USB/IP, and the usbip tool that plugs it into the VM's
# virtual USB port. Made once, in a container of their own, into
# ~/transom-work/usb-printer (about 60 MB; needs the internet); nothing of
# them is in Transom. Run: tests/usb-printer/build.sh
set -euo pipefail
COMMIT=fdc19f32b3e56e56501aa1cc783745fa43cf7425
OUT="${TRANSOM_WORK:-$HOME/transom-work}/usb-printer"
mkdir -p "$OUT"
docker run --rm -v "$OUT":/out transom-test bash -euc "
    pacman -Sy --noconfirm --needed git go libppd python usbip libusb avahi libjpeg-turbo libpng >/tmp/pacman.log 2>&1 || { tail /tmp/pacman.log; exit 1; }
    git init -q /tmp/mfp && cd /tmp/mfp && git fetch -q --depth 1 https://github.com/OpenPrinting/go-mfp.git $COMMIT && git checkout -q FETCH_HEAD
    GOFLAGS=-mod=mod go build -buildvcs=false -o /out/mfp-virtual ./cmd/mfp-virtual
    rm -rf /out/lib /out/vm && mkdir -p /out/lib /out/vm
    for l in libavahi-common.so.3 libavahi-client.so.3 libjpeg.so.8 libppd.so.2 libcupsfilters.so.2 libcups.so.2; do cp -L /usr/lib/\$l /out/lib/ 2>/dev/null || true; done
    cp modeling/examples/Kyocera-ECOSYS-M2040dn.py modeling/examples/HP-LaserJet-MFP-M426fdn.py /out/
    cp /usr/bin/usbip /out/vm/ && cp -L /usr/lib/libusbip.so.0 /out/vm/
    chown -R $(id -u):$(id -g) /out"
ls -la "$OUT"
