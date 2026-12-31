# Licences

Every package in the Transom image (`image/live.ini`, with everything it
needs at run time), its version and licence, from its recipe. Transom's own
code is GPL-3.0-or-later. Written by
`tools/tb exec /work/target/release/tbuild licences live > docs/licences.md`;
don't edit it by hand. Each package's licence text is in
`/usr/share/licenses/<package>/` on the system.

| Package | Version | Licence | What it is |
|---|---|---|---|
| [acl](https://savannah.nongnu.org/projects/acl) | 2.4.0 | LGPL-2.1-or-later AND GPL-2.0-or-later | Access control list utilities and library |
| [adwaita-cursors](https://gitlab.gnome.org/GNOME/adwaita-icon-theme) | 51.0 | CC-BY-SA-3.0 OR LGPL-3.0-only | Adwaita mouse pointers (the default pointer theme) |
| [alsa-lib](https://www.alsa-project.org) | 1.2.16.1 | LGPL-2.1-or-later | ALSA sound library |
| [alsa-ucm-conf](https://www.alsa-project.org) | 1.2.16.1 | BSD-3-Clause | ALSA use-case configuration for sound devices |
| [alsa-utils](https://www.alsa-project.org) | 1.2.16 | GPL-2.0-or-later | ALSA tools: alsamixer, aplay, speaker-test |
| [android-file-transfer](https://whoozle.github.io/android-file-transfer-linux) | 4.6 | LGPL-2.1-or-later | MTP file system (FUSE) and command-line client |
| [appstream](https://www.freedesktop.org/wiki/Distributions/AppStream/) | 1.2.3 | LGPL-2.1-or-later | Library for software metadata (AppStream) |
| [at-spi2-core](https://gitlab.gnome.org/GNOME/at-spi2-core) | 2.62.2 | LGPL-2.1-or-later | Accessibility interfaces (ATK, AT-SPI) |
| [attr](https://savannah.nongnu.org/projects/attr) | 2.6.0 | LGPL-2.1-or-later AND GPL-2.0-or-later | Extended attribute support library |
| [avahi](https://avahi.org/) | 0.9rc5 | LGPL-2.1-or-later | Local network discovery (mDNS/DNS-SD) |
| [bash](https://www.gnu.org/software/bash/) | 5.3.20 | GPL-3.0-or-later | The GNU Bourne Again shell |
| [bluez](https://www.bluez.org/) | 5.88 | GPL-2.0-only AND LGPL-2.1-or-later | Bluetooth service and bluetoothctl |
| [bubblewrap](https://github.com/containers/bubblewrap) | 0.13.1 | LGPL-2.0-or-later | Unprivileged sandboxing tool |
| [bzip2](https://sourceware.org/bzip2/) | 1.0.8 | bzip2-1.0.6 | Block-sorting file compressor (libbz2) |
| [ca-certificates](https://wiki.mozilla.org/CA) | 3.135 | MPL-2.0 | Mozilla's trusted certificate authorities |
| [caddy](https://caddyserver.com/) | 2.11.7 | Apache-2.0 | Web server with automatic HTTPS |
| [cairo](https://cairographics.org/) | 1.18.6 | LGPL-2.1-only OR MPL-1.1 | 2D graphics library |
| [chrony](https://chrony-project.org) | 4.9 | GPL-2.0-only | Network time client and server |
| [cifs-utils](https://wiki.samba.org/index.php/LinuxCIFS_utils) | 7.9 | GPL-3.0-or-later | Tools for mounting Windows (SMB) shares |
| [coreutils](https://www.gnu.org/software/coreutils/) | 9.12 | GPL-3.0-or-later | The basic file, shell and text manipulation utilities |
| [cryptsetup](https://gitlab.com/cryptsetup/cryptsetup) | 2.8.9 | GPL-2.0-or-later AND LGPL-2.1-or-later | Disk encryption (LUKS) |
| [cups](https://openprinting.github.io/cups/) | 2.4.21 | Apache-2.0 WITH LLVM-exception AND BSD-3-Clause AND Zlib AND BSD-2-Clause | Printing system (CUPS) |
| [cups-filters](https://github.com/OpenPrinting/cups-filters) | 2.0.1 | Apache-2.0 WITH LLVM-exception | Printing filters for CUPS (OpenPrinting) |
| [curl](https://curl.se/) | 8.23.0 | curl | URL transfer library and tool |
| [dav1d](https://code.videolan.org/videolan/dav1d) | 1.5.5 | BSD-2-Clause | AV1 video decoder |
| [dbus](https://www.freedesktop.org/wiki/Software/dbus/) | 1.16.6 | AFL-2.1 OR GPL-2.0-or-later | D-Bus system message bus |
| [dconf](https://gitlab.gnome.org/GNOME/dconf) | 51.0 | LGPL-2.1-or-later | Configuration database system (GSettings backend) |
| [device-mapper](https://sourceware.org/dm/) | 2.03.44 | GPL-2.0-only AND LGPL-2.1-only | Device mapper library and dmsetup |
| [dhcpcd](https://roy.marples.name/projects/dhcpcd) | 10.5.3 | BSD-2-Clause | DHCP and IPv6 address client |
| [diffutils](https://www.gnu.org/software/diffutils/) | 3.12 | GPL-3.0-or-later | File comparison utilities (diff, cmp) |
| [dosfstools](https://github.com/dosfstools/dosfstools) | 4.2 | GPL-3.0-or-later | FAT filesystem tools |
| [dotconf](https://github.com/williamh/dotconf) | 1.4.1 | LGPL-2.1-only | C library for parsing configuration files |
| [dxvk](https://github.com/doitsujin/dxvk) | 3.1.1.r0.a6764047 | Zlib | Direct3D 8/9/10/11 on Vulkan (Windows DLLs) |
| [e2fsprogs](https://e2fsprogs.sourceforge.net/) | 1.47.4 | GPL-2.0-or-later | ext2/3/4 filesystem tools |
| [elfutils](https://sourceware.org/elfutils/) | 0.197 | (LGPL-3.0-or-later OR GPL-2.0-or-later) AND GPL-3.0-or-later | ELF object library (libelf; AMD GPU drivers need it) |
| [espeak-ng](https://github.com/espeak-ng/espeak-ng) | 1.52.0 | GPL-3.0-or-later AND Apache-2.0 AND BSD-2-Clause AND Unicode-DFS-2016 | Multi-lingual software speech synthesizer |
| [exfatprogs](https://github.com/exfatprogs/exfatprogs) | 1.4.5 | GPL-2.0-or-later | exFAT filesystem tools |
| [expat](https://libexpat.github.io) | 2.11.0 | MIT | XML parsing library |
| [ffmpeg](https://ffmpeg.org) | 9.1 | LGPL-2.1-or-later | Audio and video decoding libraries |
| [findutils](https://www.gnu.org/software/findutils/) | 4.11.0 | GPL-3.0-or-later | Utilities to find files |
| [flatpak](https://flatpak.org/) | 1.18.6 | LGPL-2.1-or-later | Sandboxed Linux applications |
| [fontconfig](https://www.freedesktop.org/wiki/Software/fontconfig/) | 2.18.4 | HPND AND Unicode-DFS-2016 | Finds and matches fonts |
| [freetype2](https://www.freetype.org/) | 2.15.0 | FTL OR GPL-2.0-or-later | Font rendering library (used by XWayland's core fonts) |
| [fribidi](https://github.com/fribidi/fribidi) | 1.0.18 | LGPL-2.1-or-later | Unicode bidirectional algorithm |
| [fuse-overlayfs](https://github.com/containers/fuse-overlayfs) | 1.18 | GPL-2.0-or-later | Overlay filesystem in user space |
| [fuse3](https://github.com/libfuse/libfuse) | 3.18.3 | LGPL-2.1-only | Filesystems in user space (library) |
| [gamescope](https://github.com/ValveSoftware/gamescope) | 3.17.1 | BSD-2-Clause AND BSD-3-Clause AND LicenseRef-Reshade | Micro-compositor for games, with FSR upscaling |
| [gawk](https://www.gnu.org/software/gawk/) | 5.4.1 | GPL-3.0-or-later | GNU version of awk |
| [gcc](https://gcc.gnu.org) | 16.2.1+r23+gd564253eb6c8 | GPL-3.0-or-later WITH GCC-exception-3.1 | GNU compiler run-time libraries (libgcc_s, libstdc++, libgomp, libatomic) |
| [gdk-pixbuf2](https://gitlab.gnome.org/GNOME/gdk-pixbuf) | 2.44.8 | LGPL-2.1-or-later | Image loading library (PNG) |
| [ghostscript](https://www.ghostscript.com/) | 10.08.0 | AGPL-3.0-or-later | PostScript and PDF interpreter (for printing) |
| [glib2](https://gitlab.gnome.org/GNOME/glib) | 2.90.2 | LGPL-2.1-or-later | Low-level core library (GLib, GObject, GIO) |
| [glibc](https://www.gnu.org/software/libc) | 2.44+r95+ga19add984c22 | GPL-2.0-or-later AND LGPL-2.1-or-later | GNU C Library |
| [glibc-locales](https://www.gnu.org/software/libc/) | 2.44+r95+ga19add984c22 | LGPL-2.1-or-later | English locales for New Zealand, Ireland, Canada, South Africa and India |
| [gmp](https://gmplib.org/) | 6.3.0 | LGPL-3.0-or-later OR GPL-2.0-or-later | Arbitrary-precision arithmetic library |
| [gnupg](https://gnupg.org/) | 2.4.9 | GPL-3.0-or-later | OpenPGP signatures and encryption (the parts for checking signatures) |
| [gnutls](https://www.gnutls.org/) | 3.8.14 | LGPL-2.1-or-later AND GPL-3.0-or-later | TLS library |
| [gobject-introspection](https://gi.readthedocs.io/) | 1.86.0 | GPL-2.0-or-later AND LGPL-2.0-or-later | Introspection system for GObject-based libraries |
| [gpgme](https://www.gnupg.org/related_software/gpgme/) | 2.3.1 | LGPL-2.1-or-later | Library for using GnuPG from programs |
| [grep](https://www.gnu.org/software/grep/) | 3.12 | GPL-3.0-or-later | Pattern-matching utilities |
| [grub](https://www.gnu.org/software/grub/) | 2.16 | GPL-3.0-or-later | Bootloader for BIOS and UEFI PCs |
| [gsettings-desktop-schemas](https://gitlab.gnome.org/GNOME/gsettings-desktop-schemas) | 51.0 | LGPL-2.1-or-later | Shared GSettings schemas for the desktop |
| [gst-libav](https://gstreamer.freedesktop.org) | 1.28.9 | LGPL-2.1-or-later | GStreamer plugin with FFmpeg's decoders |
| [gst-plugins-bad](https://gstreamer.freedesktop.org) | 1.28.9 | LGPL-2.1-or-later | GStreamer's less-polished plugins (those Wine uses) |
| [gst-plugins-base](https://gstreamer.freedesktop.org) | 1.28.9 | LGPL-2.1-or-later | GStreamer's basic plugins and libraries |
| [gst-plugins-good](https://gstreamer.freedesktop.org) | 1.28.9 | LGPL-2.1-or-later | GStreamer's well-supported plugins (those Wine uses) |
| [gst-plugins-ugly](https://gstreamer.freedesktop.org) | 1.28.9 | LGPL-2.1-or-later | GStreamer's ASF reader |
| [gstreamer](https://gstreamer.freedesktop.org) | 1.28.9 | LGPL-2.1-or-later | Multimedia framework |
| [gtk3](https://www.gtk.org/) | 3.24.52 | LGPL-2.1-or-later | GTK 3 toolkit |
| [harfbuzz](https://harfbuzz.github.io/) | 15.2.0 | MIT | OpenType text shaping engine |
| [hicolor-icon-theme](https://gitlab.freedesktop.org/xdg/default-icon-theme) | 0.18 | GPL-2.0-or-later | Freedesktop.org Hicolor icon theme |
| [hwdata](https://github.com/vcrhonek/hwdata) | 0.412 | GPL-2.0-or-later | Hardware identification databases (for building) |
| [intel-ucode](https://github.com/intel/Intel-Linux-Processor-Microcode-Data-Files) | 20261110 | LicenseRef-Intel-microcode | Microcode updates for Intel CPUs (manufacturer drivers and firmware) |
| [iproute2](https://wiki.linuxfoundation.org/networking/iproute2) | 7.3.0 | GPL-2.0-or-later | Network configuration tools (ip, ss, bridge, tc) |
| [iputils](https://github.com/iputils/iputils) | 20250605 | GPL-2.0-or-later AND BSD-3-Clause | Network test tools (ping, tracepath, arping) |
| [iwd](https://iwd.wiki.kernel.org) | 3.12 | LGPL-2.1-or-later | Wi-Fi daemon and iwctl |
| [jalousie](https://github.com/commandline-au/jalousie) | 0.1.0 | GPL-3.0-or-later AND BSD-3-Clause AND LicenseRef-SCOWL AND MPL-2.0 AND (GPL-3.0-only OR CC-BY-SA-3.0) | Transom's web browser |
| [jbig2dec](https://jbig2dec.com/) | 0.20 | AGPL-3.0-or-later | JBIG2 image decoder |
| [json-c](https://github.com/json-c/json-c) | 0.19 | MIT | JSON library for C |
| [json-glib](https://gitlab.gnome.org/GNOME/json-glib) | 1.10.8 | LGPL-2.1-or-later | JSON library built on GLib |
| [keyutils](https://www.kernel.org/) | 1.6.3 | GPL-2.0-or-later AND LGPL-2.1-or-later | Linux key management utilities |
| [kmod](https://git.kernel.org/pub/scm/utils/kernel/kmod/kmod.git) | 34.4 | GPL-2.0-or-later AND LGPL-2.1-or-later | Kernel module tools and library |
| [krb5](https://web.mit.edu/kerberos/) | 1.22.2 | MIT | The Kerberos network authentication system |
| [lcms2](https://www.littlecms.com/) | 2.20 | MIT | Colour management library |
| [less](https://www.greenwoodsoftware.com/less/) | 710 | GPL-3.0-or-later OR BSD-2-Clause | Terminal pager |
| [libarchive](https://libarchive.org/) | 3.8.11 | BSD-2-Clause | Multi-format archive and compression library |
| [libassuan](https://www.gnupg.org/related_software/libassuan/) | 3.0.0 | LGPL-2.1-or-later | IPC library used by GnuPG and gpgme |
| [libcap](https://sites.google.com/site/fullycapable/) | 2.78 | BSD-3-Clause OR GPL-2.0-only | POSIX 1003.1e capabilities library |
| [libcap-ng](https://people.redhat.com/sgrubb/libcap-ng/) | 1.0 | GPL-2.0-or-later AND LGPL-2.1-or-later | Library for using POSIX capabilities easily |
| [libcupsfilters](https://github.com/OpenPrinting/libcupsfilters) | 2.2.1.r108.g3bf18925 | Apache-2.0 WITH LLVM-exception | Printing filter library (OpenPrinting) |
| [libdaemon](http://0pointer.de/lennart/projects/libdaemon/) | 0.14 | LGPL-2.1-or-later | Library for writing Unix daemons |
| [libdecor](https://gitlab.freedesktop.org/libdecor/libdecor) | 0.2.5 | MIT | Client-side decorations library for Wayland clients |
| [libdisplay-info](https://gitlab.freedesktop.org/emersion/libdisplay-info) | 0.3.0 | MIT | Monitor information (EDID) parsing |
| [libdrm](https://dri.freedesktop.org/) | 2.4.134 | MIT | Direct Rendering Manager library (talks to GPU drivers) |
| [libepoxy](https://github.com/anholt/libepoxy) | 1.5.10 | MIT | OpenGL function pointer library (used by XWayland) |
| [libevdev](https://www.freedesktop.org/wiki/Software/libevdev/) | 1.14.0 | MIT | Input device event library |
| [libffi](https://sourceware.org/libffi/) | 3.8.3 | MIT | Foreign function interface library (used by Wayland) |
| [libfontenc](https://gitlab.freedesktop.org/xorg/lib/libfontenc) | 1.1.10 | MIT | X11 font encoding library |
| [libfreeaptx](https://github.com/regularhunter/libfreeaptx) | 0.2.2 | LGPL-2.1-or-later | aptX and aptX HD Bluetooth audio codecs |
| [libfyaml](https://github.com/pantoniou/libfyaml) | 0.9.6 | MIT | YAML parser and emitter |
| [libgcrypt](https://www.gnupg.org/related_software/libgcrypt/) | 1.12.5 | LGPL-2.1-or-later | General purpose cryptographic library, for GnuPG |
| [libglvnd](https://gitlab.freedesktop.org/glvnd/libglvnd) | 1.7.0 | BSD-like | OpenGL dispatch library (libGL, libEGL, libGLX, libGLESv2) |
| [libgpg-error](https://www.gnupg.org/related_software/libgpg-error/) | 1.62 | LGPL-2.1-or-later | Error codes shared by GnuPG's libraries |
| [libice](https://xorg.freedesktop.org/) | 1.1.2 | MIT-open-group | X11 Inter-Client Exchange library |
| [libinput](https://wayland.freedesktop.org/libinput/doc/latest/) | 1.32.0 | MIT | Input device handling (keyboards, mice, touchpads) for Wayland |
| [libjpeg-turbo](https://libjpeg-turbo.org/) | 3.2.1 | BSD-3-Clause AND IJG | JPEG image library |
| [libksba](https://www.gnupg.org/related_software/libksba/) | 1.8.1 | LGPL-3.0-or-later OR GPL-2.0-or-later | X.509 and CMS library, for GnuPG |
| [liblouis](https://liblouis.io/) | 3.40.0 | LGPL-2.1-or-later AND GPL-3.0-or-later | Braille translator and back-translator |
| [libmnl](https://www.netfilter.org/projects/libmnl/) | 1.0.5 | LGPL-2.1-or-later | Minimal netlink library |
| [libmtp](https://libmtp.sourceforge.net) | 1.1.23 | LGPL-2.1-or-later | Media Transfer Protocol library |
| [libnftnl](https://www.netfilter.org/projects/libnftnl/) | 1.3.2 | GPL-2.0-or-later | Library for the nf_tables firewall interface |
| [libnl](https://github.com/thom311/libnl/) | 3.12.0 | LGPL-2.1-only | Library for applications dealing with netlink sockets |
| [libpciaccess](https://gitlab.freedesktop.org/xorg/lib/libpciaccess) | 0.19 | LicenseRef-libpciaccess | PCI device access library |
| [libpng](http://www.libpng.org/pub/png/libpng.html) | 1.6.59 | Libpng | PNG image library |
| [libppd](https://github.com/OpenPrinting/libppd) | 2.1.1 | Apache-2.0 WITH LLVM-exception | PPD printer description library (OpenPrinting) |
| [libpulse](https://www.freedesktop.org/wiki/Software/PulseAudio/) | 17.0 | LGPL-2.1-or-later | PulseAudio client library (the server is PipeWire's) |
| [libseccomp](https://github.com/seccomp/libseccomp) | 2.6.2 | LGPL-2.1-only | Library for system call filters |
| [libsm](https://xorg.freedesktop.org/) | 1.2.6 | MIT | X11 Session Management library |
| [libsndfile](https://libsndfile.github.io/libsndfile/) | 1.2.2 | LGPL-2.1-or-later | Library for reading and writing sound files |
| [libsonic](https://github.com/waywardgeek/sonic) | 0.2.0 | Apache-2.0 | Library for speeding up or slowing down speech |
| [libtasn1](https://www.gnu.org/software/libtasn1/) | 4.21.0 | LGPL-2.1-or-later | ASN.1 library |
| [libtiff](http://www.simplesystems.org/libtiff/) | 4.7.2 | libtiff | TIFF image library |
| [libusb](https://libusb.info/) | 1.0.30 | LGPL-2.1-or-later | Library for USB device access |
| [libx11](https://gitlab.freedesktop.org/xorg/lib/libx11) | 1.8.14 | MIT AND X11 | X11 client library (Xlib) |
| [libxau](https://xorg.freedesktop.org/) | 1.0.12 | MIT-open-group | X11 authorisation library |
| [libxcb](https://gitlab.freedesktop.org/xorg/lib/libxcb) | 1.17.0 | X11 | X11 client library (XCB) |
| [libxcomposite](https://xorg.freedesktop.org/) | 0.4.7 | HPND-sell-variant | X11 Composite extension library |
| [libxcrypt](https://github.com/besser82/libxcrypt) | 4.5.2 | LGPL-2.1-or-later | Password hashing library (crypt, yescrypt) |
| [libxcursor](https://xorg.freedesktop.org/) | 1.2.3 | HPND-sell-variant | X11 cursor management library |
| [libxcvt](https://gitlab.freedesktop.org/xorg/lib/libxcvt) | 0.1.3 | MIT AND HPND-sell-variant | Display mode timing calculations (VESA CVT) |
| [libxdamage](https://xorg.freedesktop.org/) | 1.1.7 | HPND-sell-variant | X11 damaged region extension library |
| [libxdmcp](https://gitlab.freedesktop.org/xorg/lib/libxdmcp) | 1.1.5 | MIT-open-group | X11 display manager control library |
| [libxext](https://gitlab.freedesktop.org/xorg/lib/libxext) | 1.3.7 | LicenseRef-libxext | X11 extension library |
| [libxfixes](https://xorg.freedesktop.org/) | 6.0.2 | MIT AND HPND-sell-variant | X11 fixes extension library |
| [libxfont2](https://xorg.freedesktop.org/) | 2.0.10 | BSD-2-Clause AND BSD-4-Clause-UC AND HPND-sell-variant AND MIT-open-group AND SMLNJ AND X11 | X11 core font library (used by XWayland) |
| [libxi](https://xorg.freedesktop.org/) | 1.8.4 | MIT AND X11 | X11 Input extension library |
| [libxinerama](https://xorg.freedesktop.org/) | 1.1.6 | MIT-open-group | X11 Xinerama extension library |
| [libxkbcommon](https://xkbcommon.org/) | 1.13.2 | MIT | Keyboard layout handling (XKB) for Wayland and X11 |
| [libxkbfile](https://gitlab.freedesktop.org/xorg/lib/libxkbfile) | 1.2.0 | LicenseRef-libxkbfile | X11 keyboard file library |
| [libxml2](https://gitlab.gnome.org/GNOME/libxml2) | 2.15.4 | MIT | XML parsing library |
| [libxmlb](https://github.com/hughsie/libxmlb) | 0.3.30 | LGPL-2.1-or-later | Library to help create and query binary XML blobs |
| [libxmu](https://xorg.freedesktop.org/) | 1.3.1 | MIT AND X11 | X11 miscellaneous utility library |
| [libxrandr](https://xorg.freedesktop.org/) | 1.5.5 | HPND-sell-variant | X11 screen resize/rotate extension library |
| [libxrender](https://xorg.freedesktop.org/) | 0.9.13 | HPND-sell-variant | X11 rendering extension library |
| [libxres](https://xorg.freedesktop.org/) | 1.2.3 | X11 | X11 Resource extension library |
| [libxshmfence](https://xorg.freedesktop.org/) | 1.3.3 | HPND-sell-variant | X11 shared-memory fences |
| [libxt](https://xorg.freedesktop.org/) | 1.3.1 | MIT AND X11 | X11 Toolkit Intrinsics library |
| [libxtst](https://xorg.freedesktop.org/) | 1.2.6 | MIT AND X11 | X11 Testing (XTEST) extension library |
| [libxxf86vm](https://xorg.freedesktop.org/) | 1.1.7 | X11-distribute-modifications-variant | X11 video mode extension library |
| [linux](https://www.kernel.org/) | 7.3.7.arch1 | GPL-2.0-only | The Linux kernel and modules |
| [linux-firmware](https://gitlab.com/kernel-firmware/linux-firmware) | 20261124 | LicenseRef-WHENCE | Firmware files for Linux (manufacturer drivers and firmware) |
| [llvm](https://llvm.org) | 23.1.5 | Apache-2.0 WITH LLVM-exception | LLVM compiler infrastructure (libLLVM; clang for building only) |
| [lua](https://www.lua.org/) | 5.5.1 | MIT | Lua 5.5, a small scripting language |
| [luajit](https://luajit.org/) | 2.1.1795877850 | MIT | Just-in-time compiler for Lua |
| [lz4](https://lz4.github.io/lz4/) | 1.11.1 | GPL-2.0-or-later AND BSD-2-Clause | Extremely fast compression algorithm |
| [lzo](https://www.oberhumer.com/opensource/lzo) | 2.10 | GPL-2.0-or-later | Portable lossless data compression library |
| [memtest86plus](https://www.memtest.org) | 9.10 | GPL-2.0-only | Memory tester that starts from the boot menu |
| [mesa](https://www.mesa3d.org) | 26.3.1 | MIT AND BSD-3-Clause AND SGI-B-2.0 | OpenGL and Vulkan drivers (AMD, Intel, NVIDIA open, VMs, software) |
| [mpdecimal](https://www.bytereef.org/mpdecimal/) | 4.0.1 | BSD-2-Clause | Arbitrary precision decimal arithmetic library |
| [mtdev](https://bitmath.org/code/mtdev/) | 1.1.7 | MIT | Multi-touch protocol translation library |
| [ncurses](https://invisible-island.net/ncurses/) | 6.6 | MIT-open-group | Terminal control library |
| [nettle](https://www.lysator.liu.se/~nisse/nettle/) | 4.0 | LGPL-3.0-or-later OR GPL-2.0-or-later | Low-level cryptographic library |
| [nftables](https://www.netfilter.org/projects/nftables/) | 1.1.7 | GPL-2.0-only | Firewall rules tool for the kernel's nf_tables (nft) |
| [npth](https://www.gnupg.org/related_software/npth/) | 1.8 | LGPL-2.1-or-later | The new portable threads library, for GnuPG |
| [nspr](https://firefox-source-docs.mozilla.org/nspr/index.html) | 4.41 | MPL-2.0 | Netscape Portable Runtime |
| [nss](https://firefox-source-docs.mozilla.org/security/nss/index.html) | 3.135 | MPL-2.0 | Network Security Services |
| [nss-mdns](https://github.com/avahi/nss-mdns) | 0.15.1 | LGPL-2.1-or-later | Host name lookups over mDNS (.local names) |
| [ntfsprogs-plus](https://github.com/ntfsprogs-plus/ntfsprogs-plus) | 1.0.0 | GPL-2.0-or-later | NTFS check and repair (ntfsck) and tools |
| [nvidia](https://www.nvidia.com/en-us/drivers/unix/) | 580.196.11 | LicenseRef-NVIDIA-Driver AND (MIT OR GPL-2.0-only) | NVIDIA graphics driver, 580 branch (manufacturer drivers and firmware) |
| [openconnect](https://www.infradead.org/openconnect/) | 9.21 | LGPL-2.1-only | VPN client for Cisco AnyConnect and compatible servers |
| [openjpeg2](https://www.openjpeg.org/) | 2.5.4 | BSD-2-Clause | JPEG 2000 image library |
| [openldap](https://www.openldap.org/) | 2.7.2 | OLDAP-2.8 | LDAP client library and tools |
| [openresolv](https://roy.marples.name/projects/openresolv) | 3.17.4 | BSD-2-Clause | resolv.conf management framework (resolvconf) |
| [openssh](https://www.openssh.com/portable.html) | 10.6p2 | SSH-OpenSSH AND BSD-2-Clause AND BSD-3-Clause AND ISC AND MIT | SSH server and client |
| [openssl](https://www.openssl.org) | 4.1.1 | Apache-2.0 | TLS and cryptography library and tool |
| [openssl-3](https://www.openssl.org) | 3.5.10 | Apache-2.0 | TLS and cryptography libraries, OpenSSL 3.5 LTS |
| [openvpn](https://openvpn.net/community/) | 2.7.10 | GPL-2.0-only | OpenVPN tunnels |
| [opus](https://www.opus-codec.org/) | 1.6.1 | BSD-3-Clause | Opus audio codec |
| [orc](https://gitlab.freedesktop.org/gstreamer/orc) | 0.4.44 | BSD-2-Clause | Optimized Inner Loop Runtime Compiler |
| [orca](https://orca.gnome.org/) | 51.2 | LGPL-2.1-or-later | Screen reader for individuals who are blind or visually impaired |
| [ostree](https://ostreedev.github.io/ostree/) | 2026.6 | LGPL-2.0-or-later | Content-addressed object store for file trees (libostree) |
| [pango](https://www.pango.org/) | 1.59.0 | LGPL-2.0-or-later | Text layout and rendering |
| [pcaudiolib](https://github.com/espeak-ng/pcaudiolib) | 1.3 | GPL-3.0-or-later | Portable C audio library |
| [pciutils](https://mj.ucw.cz/sw/pciutils/) | 3.15.0 | GPL-2.0-only | PCI bus configuration space access library and tools (lspci) |
| [pcre2](https://www.pcre.org/) | 10.49 | BSD-3-Clause WITH PCRE2-exception | Perl-compatible regular expression library |
| [pdfio](https://www.msweet.org/pdfio/) | 1.6.7 | Apache-2.0 | PDF reading and writing library |
| [pipewire](https://pipewire.org) | 1.6.12 | MIT | Sound and video server (with PulseAudio and ALSA compatibility) |
| [pixman](https://gitlab.freedesktop.org/pixman/pixman) | 0.46.4 | MIT | Pixel drawing library (software rendering) |
| [pkcs11-helper](https://github.com/OpenSC/pkcs11-helper) | 1.31.0 | GPL-2.0-only OR BSD-3-Clause | Library that simplifies using PKCS#11 providers |
| [popt](https://github.com/rpm-software-management/popt) | 1.19 | MIT | Command-line option parsing library |
| [procps-ng](https://gitlab.com/procps-ng/procps) | 4.0.7 | GPL-2.0-or-later AND LGPL-2.0-or-later | Utilities for monitoring processes and memory |
| [python](https://www.python.org/) | 3.14.10 | PSF-2.0 | The Python programming language |
| [python-cairo](https://pycairo.readthedocs.io/) | 1.29.2 | LGPL-2.1-only OR MPL-1.1 | Python bindings for the cairo graphics library |
| [python-dasbus](https://github.com/dasbus-project/dasbus) | 1.7 | LGPL-2.1-only | DBus library in Python 3 |
| [python-gobject](https://pygobject.gnome.org/) | 3.58.1 | LGPL-2.1-or-later | Python bindings for GLib/GObject/GIO/GTK |
| [python-psutil](https://github.com/giampaolo/psutil) | 7.2.2 | BSD-3-Clause | Cross-platform process and system utilities module for Python |
| [python-setproctitle](https://github.com/dvarrazzo/py-setproctitle) | 1.3.8 | BSD-3-Clause | Allows a Python process to change its process title |
| [quill](https://github.com/commandline-au/quill) | 0.1.0 | LicenseRef-Quill-1.0 | Transom's scripting language (Quill) |
| [readline](https://tiswww.case.edu/php/chet/readline/rltop.html) | 8.3.6 | GPL-3.0-or-later | GNU line-editing library |
| [samba](https://www.samba.org/) | 4.25.1 | GPL-3.0-or-later | Windows file sharing (SMB) server and client |
| [sane](http://www.sane-project.org/) | 1.4.0 | GPL-2.0-or-later WITH SANE-exception | Scanner drivers (SANE backends) and scanimage |
| [sane-airscan](https://github.com/alexpevzner/sane-airscan) | 0.99.38 | GPL-2.0-or-later WITH SANE-exception AND MIT | SANE backend for network scanners (eSCL / AirScan and WSD) |
| [sbc](https://www.bluez.org/) | 2.2 | GPL-2.0-or-later AND LGPL-2.1-or-later | Bluetooth SBC audio codec |
| [sdl2-compat](https://github.com/libsdl-org/sdl2-compat) | 2.32.74 | Zlib | SDL 2 on SDL 3 |
| [sdl3](https://www.libsdl.org) | 3.4.22 | Zlib | Simple DirectMedia Layer 3 |
| [seatd](https://sr.ht/~kennylevinsen/seatd/) | 0.9.3 | MIT | Seat management: gives the compositor access to screen and input devices |
| [sed](https://www.gnu.org/software/sed/) | 4.10 | GPL-3.0-or-later | Stream editor |
| [shared-mime-info](https://gitlab.freedesktop.org/xdg/shared-mime-info) | 2.5.1 | GPL-2.0-or-later | The freedesktop.org database of file types |
| [shim-signed](https://github.com/rhboot/shim) | 16.1 | BSD-2-Clause | Microsoft-signed UEFI first-stage loader (Fedora's build) and MokManager |
| [smartmontools](https://www.smartmontools.org) | 7.5 | GPL-2.0-or-later | smartctl: reads a disk's S.M.A.R.T. health record |
| [speech-dispatcher](https://freebsoft.org/speechd) | 0.12.1 | GPL-2.0-or-later AND LGPL-2.1-or-later | High-level device independent layer for speech synthesis |
| [spirv-tools](https://www.khronos.org/spirv/) | 1.4.363.0 | Apache-2.0 | SPIR-V tools and optimiser library |
| [sqlite](https://www.sqlite.org/) | 3.55.0 | LicenseRef-Sqlite | SQL database engine library |
| [steam-devices](https://github.com/ValveSoftware/steam-devices) | 0.0.20260625 | MIT | udev rules for game controllers and VR headsets used through Steam |
| [strongswan](https://www.strongswan.org) | 6.2.0 | GPL-2.0-only | IPsec IKEv2 VPN client |
| [talloc](https://talloc.samba.org/) | 2.5.0 | LGPL-3.0-or-later | Hierarchical pool based memory allocator |
| transom-base | 0.1.0 | GPL-3.0-or-later | Transom base files |
| transom-compositor | 0.1.0 | GPL-3.0-or-later AND MIT | Transom Wayland compositor (with XWayland) |
| transom-desktop | 0.1.0 | GPL-3.0-or-later AND GPL-3.0-only AND CC-BY-4.0 | Transom desktop shell and core apps |
| transom-init | 0.1.0 | GPL-3.0-or-later | Transom start-up, services, accounts, authorisation, drive letters and the transom command |
| [ttf-cascadia-code](https://github.com/microsoft/cascadia-code) | 2407.24 | OFL-1.1 | Cascadia Code and Cascadia Mono, fixed-width fonts from Microsoft |
| [ttf-dejavu](https://dejavu-fonts.github.io) | 2.37 | Bitstream-Vera | DejaVu Sans, a font with a wide range of symbols and scripts |
| [ttf-dseg](https://github.com/keshikan/DSEG) | 0.46 | OFL-1.1 | DSEG7 Classic, a seven-segment display font |
| [ttf-liberation](https://github.com/liberationfonts/liberation-fonts) | 2.1.5 | OFL-1.1 | Fonts with the letter widths of Arial, Times New Roman and Courier New |
| [ttf-noto-emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) | 2026.03.12 | OFL-1.1 | Noto Emoji, emoji drawn in outline |
| [ttf-selawik](https://github.com/microsoft/Selawik) | 1.01 | OFL-1.1 | Selawik, an open-source font metric-compatible with Segoe UI |
| [tzdata](https://www.iana.org/time-zones) | 2026f | LicenseRef-PublicDomain | Time zone data |
| [udev](https://systemd.io) | 262.2 | GPL-2.0-or-later AND LGPL-2.1-or-later | Device manager: udevd, udevadm, device rules and hardware database |
| [usbutils](https://git.kernel.org/pub/scm/linux/kernel/git/gregkh/usbutils.git/) | 020 | GPL-2.0-only AND GPL-2.0-or-later AND GPL-3.0-only AND LGPL-2.1-or-later AND MIT AND CC0-1.0 | Tools to query connected USB devices (lsusb) |
| [util-linux](https://github.com/util-linux/util-linux) | 2.42.4 | GPL-2.0-or-later AND LGPL-2.1-or-later AND BSD-3-Clause AND BSD-4-Clause-UC AND LicenseRef-PublicDomain | System utilities: mounting, disks, terminals, namespaces |
| [vkd3d-proton](https://github.com/HansKristian-Work/vkd3d-proton) | 3.0.1.r0.212991fc | LGPL-2.1-or-later | Direct3D 12 on Vulkan (Windows DLLs) |
| [vpnc-scripts](https://gitlab.com/openconnect/vpnc-scripts) | 0.5.3.r557.r241 | GPL-2.0-or-later | Routing and DNS setup script for OpenConnect |
| [vulkan-icd-loader](https://www.vulkan.org/) | 1.4.363.0 | Apache-2.0 | Vulkan loader (libvulkan) |
| [wayland](https://wayland.freedesktop.org/) | 1.26.0 | MIT | Wayland display protocol libraries and scanner |
| [wine](https://github.com/ValveSoftware/wine) | 11.0.2e | LGPL-2.1-or-later | Runs Windows programs (Proton's Wine) |
| [wine-mono](https://wiki.winehq.org/Mono) | 10.4.1 | LGPL-2.1-or-later AND MIT AND MS-PL AND Zlib | .NET Framework for Wine (Mono) |
| [wireguard-tools](https://www.wireguard.com/) | 1.0.20260223 | GPL-2.0-only | WireGuard tools: wg and wg-quick |
| [wireless-regdb](https://wireless.wiki.kernel.org/en/developers/regulatory/wireless-regdb) | 2026.09.03 | ISC | Wi-Fi regulatory database (regulatory.db) |
| [wireplumber](https://pipewire.pages.freedesktop.org/wireplumber/) | 0.5.19 | MIT | Session manager for PipeWire |
| [xcb-util-keysyms](https://xcb.freedesktop.org) | 0.4.1 | X11-distribute-modifications-variant | XCB key symbol helpers |
| [xcb-util-wm](https://xcb.freedesktop.org/) | 0.4.2 | X11 | XCB utility libraries for ICCCM and EWMH |
| [xdg-dbus-proxy](https://github.com/flatpak/xdg-dbus-proxy) | 0.1.9 | LGPL-2.1-or-later | Filtering proxy for D-Bus connections |
| [xdg-desktop-portal](https://github.com/flatpak/xdg-desktop-portal) | 1.22.1 | LGPL-2.1-or-later | Desktop integration portals for sandboxed apps |
| [xkeyboard-config](https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config) | 2.49 | LicenseRef-xkeyboard-config | Keyboard layouts (XKB data) |
| [xorg-xkbcomp](https://gitlab.freedesktop.org/xorg/app/xkbcomp) | 1.5.0 | LicenseRef-xkbcomp | Keymap compiler (XWayland runs it for every keymap) |
| [xorg-xwayland](https://xorg.freedesktop.org) | 24.1.15 | LicenseRef-Adobe-Display-PostScript AND BSD-3-Clause AND LicenseRef-DEC-3-Clause AND HPND AND LicenseRef-HPND-sell-MIT-disclaimer-xserver AND HPND-sell-variant AND ICU AND ISC AND MIT AND MIT-open-group AND NTP AND SGI-B-2.0 AND SMLNJ AND X11 AND X11-distribute-modifications-variant | XWayland: runs X11 programs under the Wayland compositor |
| [xz](https://tukaani.org/xz/) | 5.8.5 | 0BSD AND GPL-2.0-or-later | LZMA compression library and tool |
| [zlib](https://www.zlib.net/) | 1.4 | Zlib | Compression library implementing deflate |
| [zstd](https://facebook.github.io/zstd/) | 1.6.0 | BSD-3-Clause OR GPL-2.0-only | Zstandard fast real-time compression |

249 packages. Licences used: (LGPL-3.0-or-later OR GPL-2.0-or-later) AND GPL-3.0-or-later (1), 0BSD AND GPL-2.0-or-later (1), AFL-2.1 OR GPL-2.0-or-later (1), AGPL-3.0-or-later (2), Apache-2.0 (7), Apache-2.0 WITH LLVM-exception (4), Apache-2.0 WITH LLVM-exception AND BSD-3-Clause AND Zlib AND BSD-2-Clause (1), BSD-2-Clause (8), BSD-2-Clause AND BSD-3-Clause AND LicenseRef-Reshade (1), BSD-2-Clause AND BSD-4-Clause-UC AND HPND-sell-variant AND MIT-open-group AND SMLNJ AND X11 (1), BSD-3-Clause (4), BSD-3-Clause AND IJG (1), BSD-3-Clause OR GPL-2.0-only (2), BSD-3-Clause WITH PCRE2-exception (1), BSD-like (1), Bitstream-Vera (1), CC-BY-SA-3.0 OR LGPL-3.0-only (1), FTL OR GPL-2.0-or-later (1), GPL-2.0-only (8), GPL-2.0-only AND GPL-2.0-or-later AND GPL-3.0-only AND LGPL-2.1-or-later AND MIT AND CC0-1.0 (1), GPL-2.0-only AND LGPL-2.1-only (1), GPL-2.0-only AND LGPL-2.1-or-later (1), GPL-2.0-only OR BSD-3-Clause (1), GPL-2.0-or-later (13), GPL-2.0-or-later AND BSD-2-Clause (1), GPL-2.0-or-later AND BSD-3-Clause (1), GPL-2.0-or-later AND LGPL-2.0-or-later (2), GPL-2.0-or-later AND LGPL-2.1-or-later (8), GPL-2.0-or-later AND LGPL-2.1-or-later AND BSD-3-Clause AND BSD-4-Clause-UC AND LicenseRef-PublicDomain (1), GPL-2.0-or-later WITH SANE-exception (1), GPL-2.0-or-later WITH SANE-exception AND MIT (1), GPL-3.0-or-later (16), GPL-3.0-or-later AND Apache-2.0 AND BSD-2-Clause AND Unicode-DFS-2016 (1), GPL-3.0-or-later AND BSD-3-Clause AND LicenseRef-SCOWL AND MPL-2.0 AND (GPL-3.0-only OR CC-BY-SA-3.0) (1), GPL-3.0-or-later AND GPL-3.0-only AND CC-BY-4.0 (1), GPL-3.0-or-later AND MIT (1), GPL-3.0-or-later OR BSD-2-Clause (1), GPL-3.0-or-later WITH GCC-exception-3.1 (1), HPND AND Unicode-DFS-2016 (1), HPND-sell-variant (6), ISC (1), LGPL-2.0-or-later (3), LGPL-2.1-only (6), LGPL-2.1-only OR MPL-1.1 (2), LGPL-2.1-or-later (44), LGPL-2.1-or-later AND GPL-2.0-or-later (2), LGPL-2.1-or-later AND GPL-3.0-or-later (2), LGPL-2.1-or-later AND MIT AND MS-PL AND Zlib (1), LGPL-3.0-or-later (1), LGPL-3.0-or-later OR GPL-2.0-or-later (3), Libpng (1), LicenseRef-Adobe-Display-PostScript AND BSD-3-Clause AND LicenseRef-DEC-3-Clause AND HPND AND LicenseRef-HPND-sell-MIT-disclaimer-xserver AND HPND-sell-variant AND ICU AND ISC AND MIT AND MIT-open-group AND NTP AND SGI-B-2.0 AND SMLNJ AND X11 AND X11-distribute-modifications-variant (1), LicenseRef-Intel-microcode (1), LicenseRef-NVIDIA-Driver AND (MIT OR GPL-2.0-only) (1), LicenseRef-PublicDomain (1), LicenseRef-Quill-1.0 (1), LicenseRef-Sqlite (1), LicenseRef-WHENCE (1), LicenseRef-libpciaccess (1), LicenseRef-libxext (1), LicenseRef-libxkbfile (1), LicenseRef-xkbcomp (1), LicenseRef-xkeyboard-config (1), MIT (27), MIT AND BSD-3-Clause AND SGI-B-2.0 (1), MIT AND HPND-sell-variant (2), MIT AND X11 (5), MIT-open-group (5), MPL-2.0 (3), OFL-1.1 (5), OLDAP-2.8 (1), PSF-2.0 (1), SSH-OpenSSH AND BSD-2-Clause AND BSD-3-Clause AND ISC AND MIT (1), X11 (3), X11-distribute-modifications-variant (2), Zlib (4), bzip2-1.0.6 (1), curl (1), libtiff (1).

## From the build environment, in every image

| What | Licence | Where from |
|---|---|---|
| GRUB 2.16 for UEFI (the signed GRUB on the EFI partition and the disc) | GPL-3.0-or-later | Arch Linux's grub package in the build container (`grub-mkimage`) |
| systemd-stub 262 (inside each signed kernel image, `*.efi`) | LGPL-2.1-or-later | Arch Linux's systemd package in the build container |

## Downloaded when asked for, not part of the image

| What | Licence | Where from |
|---|---|---|
| Jellyfin 12.4 (the Media role) | GPL-2.0-only | jellyfin.org, its own Linux build with its .NET (MIT) |
| jellyfin-ffmpeg 7.1.4 | GPL-3.0-or-later | jellyfin.org |
| Flatpak apps | each app's own | the repositories you install from (Flathub) |
| The Freelancer remake's server | MIT (Librelancer) and the user's own game data | made from the user's own copy, never distributed |
| StepHub (the StepHub role) | proprietary, licensed per customer | its own Linux package (the Step family), installed when asked for |
| Phishing Army's list of phishing sites (R12) | Phishing Army imposes no added restriction on its feeds (its upstream providers keep their rights) | phishing.army, by the list service, for Jalousie's warnings (docs/security.md) |
| HaGeZi's Threat Intelligence Feeds, medium (R12) | GPL-3.0 | github.com/hagezi/dns-blocklists (through jsDelivr), by the list service |
| URLhaus and MalwareBazaar's exports (R12, only with an administrator's abuse.ch key) | abuse.ch terms of use: authenticated users, not-for-profit use | abuse.ch, by the list service |

## Data in the image

| What | Licence | Where from |
|---|---|---|
| The emoji panel's list of emoji and their names (`src/transom-desktop/src/shell/emoji.txt`, R15), built into the desktop program | Unicode License v3 (© Unicode, Inc.) | Unicode's `emoji-test.txt`, version 16.0 (unicode.org/Public/emoji/16.0) |
| The code-signing and time-stamping roots of Microsoft's Trusted Root Program (`/usr/lib/transom/codesign`, R12) | CDLA-Permissive-2.0 (the Common CA Database's data; attribution: Common CA Database (CCADB)); root certificates are public data | the CCADB report of Microsoft's program, plus Microsoft's product roots 2010 and 2011 from microsoft.com/pki (`tools/update-codesign-roots.py`) |
