#!/bin/bash
# Installs Windows Server from the evaluation ISO and makes it a domain
# controller, unattended (about 15 minutes); the result is dc.qcow2. README.md
# says how to run it. Progress: build-serial.log, ending with BUILT.
set -e
cd /work/winserver
mkdir -p a && cp /src/tests/ad/windows-server/autounattend.xml /src/tests/ad/windows-server/setup.ps1 a/
xorrisofs -quiet -J -r -V ANSWERS -o answers.iso a
qemu-img create -q -f qcow2 dc.qcow2 40G
exec qemu-system-x86_64 -name windc -machine q35,accel=kvm -cpu host,hv_relaxed,hv_spinlocks=0x1fff,hv_vapic,hv_time -m 6144 -smp 6 \
  -drive if=none,id=d0,file=dc.qcow2,format=qcow2,cache=unsafe,discard=unmap -device ide-hd,drive=d0,bus=ide.0,bootindex=0 \
  -drive if=none,id=c0,media=cdrom,readonly=on,file=server2025-eval.iso -device ide-cd,drive=c0,bus=ide.1,bootindex=1 \
  -drive if=none,id=c1,media=cdrom,readonly=on,file=answers.iso -device ide-cd,drive=c1,bus=ide.2 \
  -netdev hubport,id=n0,hubid=0 -device e1000e,netdev=n0,mac=52:54:00:77:00:01 \
  -vga std -display none -monitor none -serial file:build-serial.log -qmp unix:qmp.sock,server,nowait
