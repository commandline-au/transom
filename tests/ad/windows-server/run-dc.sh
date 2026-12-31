#!/bin/bash
# The Windows domain controller beside a test's VM, on a network of their own
# (a QEMU socket on port 7788). Run in the test container: run-dc.sh OUTDIR
cd "$1"
qemu-img create -q -f qcow2 -b /work/winserver/dc.qcow2 -F qcow2 windc.qcow2
exec qemu-system-x86_64 -name windc -machine q35,accel=kvm -cpu host,hv_relaxed,hv_spinlocks=0x1fff,hv_vapic,hv_time -m 4096 -smp 4 \
  -drive if=none,id=d0,file=windc.qcow2,format=qcow2,cache=unsafe -device ide-hd,drive=d0,bus=ide.0 \
  -netdev dgram,id=n0,local.type=inet,local.host=127.0.0.1,local.port=7788,remote.type=inet,remote.host=127.0.0.1,remote.port=7789 -device e1000e,netdev=n0,mac=52:54:00:77:00:01 \
  -vga std -display none -monitor none -serial file:windc-serial.log -qmp unix:windc-qmp.sock,server,nowait
