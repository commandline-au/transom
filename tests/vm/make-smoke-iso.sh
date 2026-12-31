#!/usr/bin/env bash
# Builds the smoke-test ISO used by smoke-bios.ini and smoke-uefi.ini:
# Arch's stock kernel and a tiny busybox initramfs that reports which firmware
# booted it and powers off. It checks the test runner and the GRUB hybrid ISO
# path (one image boots BIOS and UEFI) before Transom has its own kernel.
#
# Run in the build container: tools/tb exec bash /src/tests/vm/make-smoke-iso.sh
set -euo pipefail
OUT=/work/out/smoke
rm -rf "$OUT"
mkdir -p "$OUT"/iso/boot/grub "$OUT"/initrd/{bin,dev,proc,sys} /work/cache/pacman

pacman -Sw --noconfirm --noprogressbar --cachedir /work/cache/pacman linux >/dev/null
pkg=$(ls -t /work/cache/pacman/linux-[0-9]*.pkg.tar.zst | head -1)
bsdtar -xf "$pkg" -C "$OUT" --include 'usr/lib/modules/*/vmlinuz'
cp "$OUT"/usr/lib/modules/*/vmlinuz "$OUT/iso/boot/vmlinuz"

cp /usr/bin/busybox "$OUT/initrd/bin/busybox"
cat > "$OUT/initrd/init" <<'EOF'
#!/bin/busybox sh
/bin/busybox mount -t proc proc /proc
/bin/busybox mount -t sysfs sys /sys
if [ -d /sys/firmware/efi ]; then fw=UEFI; else fw=BIOS; fi
echo "TRANSOM-SMOKE-OK firmware=$fw kernel=$(/bin/busybox uname -r)"
/bin/busybox poweroff -f
EOF
chmod 755 "$OUT/initrd/init"
(cd "$OUT/initrd" && find . | LC_ALL=C sort | cpio -o -H newc --reproducible --quiet | gzip -9n) > "$OUT/iso/boot/initrd.img"

cat > "$OUT/iso/boot/grub/grub.cfg" <<'EOF'
serial --unit=0 --speed=115200
terminal_input serial console
terminal_output serial console
set timeout=0
menuentry "Transom smoke test" {
    linux /boot/vmlinuz console=ttyS0 quiet
    initrd /boot/initrd.img
}
EOF
grub-mkrescue -o /work/out/smoke.iso "$OUT/iso" 2>/dev/null
echo "smoke ISO: /work/out/smoke.iso ($(du -h /work/out/smoke.iso | cut -f1))"
