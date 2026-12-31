# Transom build and test environment.
#
# Arch Linux pinned to one Arch Linux Archive snapshot, so every build sees the
# same compilers and headers. Transom tracks Arch's package versions, which
# keeps the headers here in step with what our own recipes build.
#
# The base image is pinned by digest (R14): Docker would otherwise pull the
# newest, which can't always be brought back to an older snapshot (on
# 2026-12-09 openssl and openssl-3 owned the same files). Move both together
# (docs/testing.md, "Moving the build snapshot"): a base image no newer than
# the snapshot, then a full rebuild of every recipe and a full regression.
# Build scripts run as the unprivileged 'builder' user.
FROM archlinux:base-devel@sha256:4ae23828f35c51930f5c86bb48832100e371907cd9762bd1a1ff5dcee6dae062
ARG SNAPSHOT=2026/12/09
RUN echo "Server = https://archive.archlinux.org/repos/${SNAPSHOT}/\$repo/os/\$arch" > /etc/pacman.d/mirrorlist \
 && sed -i 's/^#\?ParallelDownloads.*/ParallelDownloads = 8/' /etc/pacman.conf \
 && pacman -Syyuu --noconfirm \
 && pacman -S --noconfirm --needed \
      rust clang lld llvm cmake meson ninja python python-packaging git curl zstd xz cpio \
      bc perl rsync libisoburn mtools dosfstools grub erofs-utils e2fsprogs libfaketime \
      qemu-system-x86 qemu-img edk2-ovmf busybox rust-musl cryptsetup openssh \
 && pacman -Scc --noconfirm \
 && useradd -m -u 1000 -U builder \
 && echo "${SNAPSHOT}" > /etc/transom-snapshot
# QEMU's virtio graphics devices (tvm's virtio and virtio2 displays), which
# Arch packages separately.
RUN pacman -S --noconfirm --needed qemu-hw-display-virtio-gpu qemu-hw-display-virtio-gpu-pci qemu-hw-display-virtio-vga \
 && pacman -Scc --noconfirm
ENV CARGO_HOME=/work/cargo
WORKDIR /work
# Secure Boot (docs/updates.md): sbsign signs GRUB and the kernel images,
# ukify joins kernel, initramfs and command line into one signed file, and
# virt-fw-vars makes UEFI variables with Microsoft's keys for the tests.
RUN pacman -S --noconfirm --needed sbsigntools systemd-ukify virt-firmware \
 && pacman -Scc --noconfirm
# mkntfs and ntfscp make the NTFS test stick (tests/vm/drives-ntfs-dirty.ini).
RUN pacman -S --noconfirm --needed ntfsprogs \
 && pacman -Scc --noconfirm
