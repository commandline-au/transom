#!/usr/bin/env bash
# Builds the extra media the live tests use: small ext4 data disks labelled
# TRANSOM-DATA (plain, with test settings, with broken settings, with test
# accounts, with SSH on, the Server profile, with the graphics test programs, with the test
# web pages) and two
# deliberately tampered live ISOs.
# Run: tools/tb exec bash /src/tests/vm/make-test-images.sh
set -euo pipefail
T=/work/tmp/test-disks
rm -rf "$T"
mkdir -p /work/out "$T/web" "$T/data" "$T/config/config" "$T/badconfig/config" "$T/accounts/config" "$T/ssh/config" "$T/ssh/users/robin/.ssh" "$T/gfx/tests" "$T/hw/tests" "$T/win/tests"

disk() { # disk <name> <folder> [size]
    rm -f "/work/out/$1.img"
    mke2fs -q -t ext4 -L TRANSOM-DATA -E root_owner=0:0 -d "$2" "/work/out/$1.img" "${3:-64M}"
}

echo "hello from the test disk" > "$T/data/hello.txt"
disk test-data "$T/data"

# Jalousie's test pages (tests/web), in /data/web.
cp -r /src/tests/web "$T/web/web"
# 1 GB: room for Flatpak (tests/vm/flatpak.ini), whose store wants 500 MB free.
disk test-web "$T/web" 1G

# Line numbers matter: tests/vm/init-config.ini checks them.
cat > "$T/config/config/system.ini" <<'EOF'
[system]
hostname = testbox
log_size = 4K
log_keep = 2

[startup]
ticker = yes

; A test service: a line every 10 ms, so its log is rotated within seconds.
[services.ticker]
description = Test service that writes a numbered line every 10 ms
exec = /usr/bin/bash -c 'n=0; while :; do echo "tick $n"; n=$((n+1)); sleep 0.01; done'
group = apps
memory_max = 64M
EOF
disk test-config "$T/config"

cat > "$T/badconfig/config/system.ini" <<'EOF'
; A misspelt section name: the whole file must be ignored, with a message.
[system]
hostname = wrong
[sytem]
hostname = x
EOF
disk test-badconfig "$T/badconfig"

# Two test accounts (tests/vm/auth-accounts.ini). Hashes are made fresh with
# the same yescrypt code transom-authd uses.
hash() { printf '%s\n' "$1" | /work/target/release/transom password-hash; }
cat > "$T/accounts/config/accounts.ini" <<'EOF2'
[accounts.robin]
full_name = Robin (test administrator)
role = administrator
uid = 1000

[accounts.kid]
full_name = Kid (test standard account)
role = standard
uid = 1001
EOF2
cat > "$T/accounts/config/passwords.ini" <<EOF2
[robin]
hash = $(hash robin-password-1)
changed = 20000

[kid]
hash = $(hash kid-password-1)
changed = 20000
EOF2
chmod 600 "$T/accounts/config/passwords.ini"
disk test-accounts "$T/accounts"

# SSH switched on, the same accounts, and a key for robin (tests/vm/net-ssh.ini).
# Line numbers matter: the test checks [startup] sshd is line 2.
cat > "$T/ssh/config/system.ini" <<'EOF2'
[startup]
sshd = yes
EOF2
cp "$T/accounts/config/accounts.ini" "$T/accounts/config/passwords.ini" "$T/ssh/config/"
ssh-keygen -q -t ed25519 -N '' -C test -f "$T/key"
cp "$T/key.pub" "$T/ssh/users/robin/.ssh/authorized_keys"
chmod 700 "$T/ssh/users/robin" "$T/ssh/users/robin/.ssh"
chmod 600 "$T/ssh/users/robin/.ssh/authorized_keys"
chown -R 1000:1000 "$T/ssh/users/robin"
disk test-ssh "$T/ssh"

# The same accounts, with drive approval already begun (R13,
# tests/vm/drives-approval.ini): internal disks found at start wait for an
# administrator.
mkdir -p "$T/approval/config"
cp "$T/accounts/config/accounts.ini" "$T/accounts/config/passwords.ini" "$T/approval/config/"
printf '[approval]\nstarted = yes\n' > "$T/approval/config/drives.ini"
disk test-approval "$T/approval"

# The same accounts and a limited one, lim (R13, tests/vm/limited-*.ini).
mkdir -p "$T/limited/config"
cp "$T/approval/config/drives.ini" "$T/limited/config/"
{ cat "$T/accounts/config/accounts.ini"; printf '\n[accounts.lim]\nfull_name = Lim (test limited account)\nrole = limited\nuid = 1002\n'; } > "$T/limited/config/accounts.ini"
{ cat "$T/accounts/config/passwords.ini"; printf '\n[lim]\nhash = %s\nchanged = 20000\n' "$(hash lim-password-1)"; } > "$T/limited/config/passwords.ini"
chmod 600 "$T/limited/config/passwords.ini"
disk test-limited "$T/limited"

# A kiosk (R13, tests/vm/kiosk.ini): lim signed in by itself, Notepad as the
# whole desktop.
mkdir -p "$T/kiosk/config"
cp -a "$T/limited/config/." "$T/kiosk/config/"
printf '[kiosk]\nenabled = yes\naccount = lim\napp = transom-notepad\n' > "$T/kiosk/config/system.ini"
disk test-kiosk "$T/kiosk"

# The same accounts on a computer whose DNS server is the test domain
# controller (tests/ad/start-dc.sh: QEMU's user network shows the test's
# container as 10.0.2.2), for tests/vm/domain-*.ini.
mkdir -p "$T/domain/config"
cp "$T/approval/config/drives.ini" "$T/accounts/config/accounts.ini" "$T/accounts/config/passwords.ini" "$T/domain/config/"
printf '[network]\ndns = 10.0.2.2\n' > "$T/domain/config/system.ini"
disk test-domain "$T/domain"

# The Server profile (docs/roles.md): no desktop, its services off, the Web
# role on, the same accounts (tests/vm/server-headless.ini).
mkdir -p "$T/server/config" "$T/server/users/Public/Website"
cat > "$T/server/config/system.ini" <<'EOF2'
[roles.desktop]
enabled = no

[startup]
seatd = no
bluetooth = no
printing = no
discovery = no
web = yes
EOF2
cp "$T/accounts/config/accounts.ini" "$T/accounts/config/passwords.ini" "$T/server/config/"
echo '<h1>Served headless</h1>' > "$T/server/users/Public/Website/index.html"
disk test-server "$T/server"

# The remote desktop switched on, with the test accounts
# (tests/vm/remote-desktop.ini).
mkdir -p "$T/remote/config"
cp "$T/accounts/config/accounts.ini" "$T/accounts/config/passwords.ini" "$T/remote/config/"
printf '[startup]\nremote-desktop = yes\n' > "$T/remote/config/system.ini"
disk test-remote "$T/remote"

# A game server (tests/vm/gameserver.ini): its section in the settings, and
# a stand-in server to install (a script: where it runs and as whom, a save
# in its folder, whether it can read the settings, and its console).
mkdir -p "$T/gameserver/config" "$T/gameserver/import/echo"
cat > "$T/gameserver/config/system.ini" <<'EOF2'
[gameservers.echo]
description = a stand-in for a test
exec = ./run.sh --world test
ports = udp/27015, tcp/27015
enabled = yes
EOF2
cat > "$T/gameserver/import/echo/run.sh" <<'EOF2'
#!/bin/bash
echo "echo server up in $(pwd) as $(id -un) with $*"
date > saved.txt && echo "saved a world"
if cat /config/accounts.ini > /dev/null 2>&1; then echo "READ-THE-SETTINGS"; else echo "settings out of reach"; fi
while read -r line; do echo "said: $line"; done
EOF2
chmod 755 "$T/gameserver/import/echo/run.sh"
disk test-gameserver "$T/gameserver"

# Another system on a 40 GB disk (tests/vm/install-beside.ini): a GPT disk
# with an EFI system partition whose "Windows" (a GRUB of its own that says
# so on the serial line) is also the fallback loader, a data partition with
# a file to keep, and 38 GB free.
B="$T/beside"; mkdir -p "$B/esp/EFI/Microsoft/Boot" "$B/esp/EFI/BOOT" "$B/other"
cat > "$B/other.cfg" <<'EOF2'
serial --unit=0 --speed=115200
terminal_output serial console
echo "OTHER-SYSTEM-STARTED"
sleep 600
EOF2
grub-mkstandalone -O x86_64-efi -o "$B/esp/EFI/Microsoft/Boot/bootmgfw.efi" "boot/grub/grub.cfg=$B/other.cfg"
cp "$B/esp/EFI/Microsoft/Boot/bootmgfw.efi" "$B/esp/EFI/BOOT/BOOTX64.EFI"
echo "the other system's own files" > "$B/other/precious.txt"
rm -f /work/out/test-beside.img "$B/esp.img" "$B/other.img"
truncate -s 40G /work/out/test-beside.img
sfdisk --quiet /work/out/test-beside.img <<'EOF2'
label: gpt
size=200MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI system partition"
size=2GiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="Basic data partition"
EOF2
mkfs.fat -F 32 -n SYSTEM -C "$B/esp.img" 204800 > /dev/null
mcopy -s -i "$B/esp.img" "$B/esp/EFI" ::/
mke2fs -q -t ext4 -L OTHER -d "$B/other" "$B/other.img" 2G
dd if="$B/esp.img" of=/work/out/test-beside.img bs=1M seek=1 conv=notrunc status=none
dd if="$B/other.img" of=/work/out/test-beside.img bs=1M seek=201 conv=notrunc status=none

# A time zone and keyboard layout set (tests/vm/region.ini).
mkdir -p "$T/region/config"
printf '[system]\ntimezone = Australia/Sydney\nkeyboard = de:nodeadkeys\n' > "$T/region/config/system.ini"
disk test-region "$T/region"

# The Media role's two downloads (tests/vm/role-media.ini), fetched once into
# /work/media-package (Jellyfin 12.4 and its ffmpeg, as roles.rs pins them);
# without them there is no disk and the test can't run.
if [ -f /work/media-package/jellyfin_12.4-amd64.tar.xz ]; then
    mkdir -p "$T/media/import"
    cp /work/media-package/*.tar.xz "$T/media/import/"
    disk test-media "$T/media" 3G
fi

# The Freelancer remake's Linux server (tests/vm/role-freelancer.ini), made
# by its build-linux-server.cmd and copied to /work/fl-package. It holds
# the maintainer's own game data, so it is never in the repository; without it
# there is no disk and the test can't run.
if [ -d /work/fl-package/freelancer-server/server ]; then
    mkdir -p "$T/freelancer/import"
    cp -r /work/fl-package/freelancer-server "$T/freelancer/import/"
    disk test-freelancer "$T/freelancer" 3G
fi

# StepHub, the Step family's server (tests/vm/role-stephub.ini): its Linux
# package with the bundled Python (the Step repository's
# tools/package-linux.sh --python), unpacked in /work/stephub-package/stephub.
# It is a separate project's build, so without it there is no disk.
if [ -x /work/stephub-package/stephub/stephub ]; then
    mkdir -p "$T/stephub/import"
    cp -a /work/stephub-package/stephub "$T/stephub/import/"
    disk test-stephub "$T/stephub" 4G
fi

# The graphics test programs (src/transom-testclients, built by
# 'tools/tb tools'): tests/vm/gfx-basic.ini runs them from /data/tests
# (and explorer-drag-windows.ini its drag-and-drop program, wl-dnd).
# A FAT "USB stick" with one file (tests/vm/drives.ini).
rm -f /work/out/test-stick.img
truncate -s 32M /work/out/test-stick.img
mkfs.vfat -n STICK /work/out/test-stick.img >/dev/null
echo "from the stick" > "$T/stick.txt"
mcopy -i /work/out/test-stick.img "$T/stick.txt" ::/hello.txt
# File history's test USB drive (tests/vm/security-backup.ini): FAT at
# first, as a stick comes; the test erases it as ext4.
rm -f /work/out/test-backup.img
truncate -s 256M /work/out/test-backup.img
mkfs.vfat -n BACKUPSTICK /work/out/test-backup.img >/dev/null
# An NTFS "USB drive" left dirty, as a crash during a copy leaves it
# (tests/vm/drives-ntfs-dirty.ini).
rm -f /work/out/test-ntfs-dirty.img
truncate -s 64M /work/out/test-ntfs-dirty.img
mkntfs -q -F -Q -L SEAGATE /work/out/test-ntfs-dirty.img 2>/dev/null
# mkntfs leaves the new volume marked for checking; cleared to copy in.
ntfsfix -d /work/out/test-ntfs-dirty.img >/dev/null
echo "copied before the crash" > "$T/ntfs.txt"
ntfscp -q /work/out/test-ntfs-dirty.img "$T/ntfs.txt" hello.txt
python3 /src/tests/vm/ntfs-dirty.py /work/out/test-ntfs-dirty.img
# An ext4 "USB stick" (tests/vm/drives-linux.ini): it waits until opened.
mkdir -p "$T/linuxstick"
echo "from the ext4 stick" > "$T/linuxstick/hello.txt"
rm -f /work/out/test-ext4-stick.img
mke2fs -q -t ext4 -L LINUXSTICK -E root_owner=0:0 -d "$T/linuxstick" /work/out/test-ext4-stick.img 32M
# A Windows laptop's disks (tests/vm/drives-windows.ini). GPT: EFI,
# Microsoft reserved, Windows' volume locked by BitLocker (a made-up header
# blkid takes for one), the recovery partition, a maker's tool partition
# (no-drive-letter and required attributes) and a plain data partition. MBR:
# System Reserved, a 0x27 recovery partition and a data partition. Only
# the two data partitions get letters; the BitLocker volume is listed locked.
mkdir -p "$T/win-disks"
W="$T/win-disks"
truncate -s 128M /work/out/test-windows-gpt.img
sfdisk --quiet /work/out/test-windows-gpt.img <<'EOF2'
label: gpt
start=1MiB, size=16MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI system partition"
start=17MiB, size=8MiB, type=E3C9E316-0B5C-4DB8-817D-F92DF00215AE, name="Microsoft reserved partition"
start=25MiB, size=48MiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="Basic data partition"
start=73MiB, size=16MiB, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC, attrs="RequiredPartition GUID:63", name="Basic data partition"
start=89MiB, size=16MiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, attrs="RequiredPartition GUID:63", name="DELLSUPPORT"
start=105MiB, size=16MiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="Basic data partition"
EOF2
put() { dd if="$1" of="$2" bs=1M seek="$3" conv=notrunc status=none; }
truncate -s 16M "$W/efi" && mkfs.vfat -n SYSTEM "$W/efi" >/dev/null && put "$W/efi" /work/out/test-windows-gpt.img 1
python3 - "$W/bitlocker" <<'EOF2'
import struct, sys
b = bytearray(48 * 1024 * 1024)
b[0:3] = b"\xeb\x58\x90"; b[3:11] = b"-FVE-FS-"; b[11:13] = struct.pack("<H", 512); b[13] = 8
b[67:78] = b"NO NAME    "; b[160:176] = bytes.fromhex("3bd66749292ed84a8399f6a339e3d001")
offs = [0x100000, 0x200000, 0x300000]
for i, o in enumerate(offs):
    b[176 + 8 * i:184 + 8 * i] = struct.pack("<Q", o)
    b[o:o + 8] = b"-FVE-FS-"; b[o + 8:o + 12] = struct.pack("<HH", 64, 2)
b[510:512] = b"\x55\xaa"
open(sys.argv[1], "wb").write(b)
EOF2
put "$W/bitlocker" /work/out/test-windows-gpt.img 25
truncate -s 16M "$W/recovery" && mkntfs -q -F -Q -L Recovery "$W/recovery" 2>/dev/null && put "$W/recovery" /work/out/test-windows-gpt.img 73
truncate -s 16M "$W/tools" && mkfs.vfat -n DELLTOOLS "$W/tools" >/dev/null && put "$W/tools" /work/out/test-windows-gpt.img 89
truncate -s 16M "$W/data" && mkfs.vfat -n DATA "$W/data" >/dev/null && put "$W/data" /work/out/test-windows-gpt.img 105
truncate -s 64M /work/out/test-windows-mbr.img
sfdisk --quiet /work/out/test-windows-mbr.img <<'EOF2'
label: dos
start=1MiB, size=16MiB, type=7, bootable
start=17MiB, size=16MiB, type=27
start=33MiB, size=16MiB, type=c
EOF2
truncate -s 16M "$W/reserved" && mkntfs -q -F -Q -L "System Reserved" "$W/reserved" 2>/dev/null && put "$W/reserved" /work/out/test-windows-mbr.img 1
truncate -s 16M "$W/recovery2" && mkntfs -q -F -Q -L Recovery "$W/recovery2" 2>/dev/null && put "$W/recovery2" /work/out/test-windows-mbr.img 17
truncate -s 16M "$W/data2" && mkfs.vfat -n MBRDATA "$W/data2" >/dev/null && put "$W/data2" /work/out/test-windows-mbr.img 33
install -m755 /work/target/release/wl-colour /work/target/release/x11-colour /work/target/release/vk-colour /work/target/release/wl-cover /work/target/release/clip-png /work/target/release/clip-text /work/target/release/png-check /work/target/release/wl-dnd /work/target/release/tray-item /work/target/release/x11-hide "$T/gfx/tests/"
disk test-gfx "$T/gfx"

# The live account at 125% on the VM's screen, with the X11 test program
# (tests/vm/x11-scale.ini; the Dell M4700 runs at 125%).
mkdir -p "$T/scale/tests" "$T/scale/users/live/Settings"
install -m755 /work/target/release/x11-colour /work/target/release/x11-warp "$T/scale/tests/"
printf '[Virtual-1]\nscale = 125%%\n' > "$T/scale/users/live/Settings/displays.ini"
chown -R 1000:1000 "$T/scale/users/live"
chmod 700 "$T/scale/users/live"
disk test-scale "$T/scale"

# Hardware test programs (tests/vm/hw-devices.ini): the virtual game
# controller (src/transom-testclients) and BlueZ's virtual Bluetooth
# controllers, btvirt (only in the bluez build package, not the image).
install -m755 /work/target/release/uinput-pad "$T/hw/tests/"
tar --zstd -xf /work/pkgs/bluez/bluez-dev-*.tar.zst -C "$T" ./usr/lib/transom/test/btvirt
install -m755 "$T/usr/lib/transom/test/btvirt" "$T/hw/tests/"
# The live account's screen settings (tests/vm/hw-displays.ini): its home
# folder is the data disk's users/live.
mkdir -p "$T/hw/users/live/Settings"
printf '[Virtual-2]\nscale = 150%%\n' > "$T/hw/users/live/Settings/displays.ini"
chown -R 1000:1000 "$T/hw/users/live"
chmod 700 "$T/hw/users/live"
# btvirt runs as a service, started by the test: started from an
# administrator shell, it would end when the shell closes.
mkdir -p "$T/hw/config"
cat > "$T/hw/config/system.ini" <<'EOF'
[services.btvirt]
description = Two virtual Bluetooth controllers (tests/vm/hw-devices.ini)
exec = /usr/bin/bash -c 'modprobe hci_vhci && exec /data/tests/btvirt -l2'
EOF
disk test-hw "$T/hw"

# Windows test programs (tests/vm/win-*.ini), from the transom-wintests
# build package: wintest (64- and 32-bit), a test installer, two video
# clips, and wv2test with Microsoft's WebView2 loader.
tar --zstd -xf /work/pkgs/transom-wintests/transom-wintests-dev-*.tar.zst -C "$T" ./usr/lib/transom/test/win
install -m644 "$T"/usr/lib/transom/test/win/*.exe "$T"/usr/lib/transom/test/win/*.dll "$T"/usr/lib/transom/test/win/clip.* "$T/win/tests/"
install -m755 /work/target/release/vk-colour "$T/win/tests/"
# Media Player's and File Explorer's archives' test files (R14).
cp -r "$T"/usr/lib/transom/test/win/media "$T"/usr/lib/transom/test/win/archives "$T/win/tests/"
install -m755 /work/target/release/png-check /work/target/release/x11-raw /work/target/release/x11-cursor /work/target/release/x11-warp "$T/win/tests/"
# The first-run check (docs/security.md, tests/vm/security-*.ini): every test
# program is signed with a test root made here (never the real trust store,
# never a real publisher's key), which the disk's settings trust; and unsigned,
# tampered and "known harmful" copies of wintest, with a fake known-bad list
# naming the last.
S="$T/testsign"; rm -rf "$S"; mkdir -p "$S"
args=()
for f in "$T/win/tests/"*.exe; do
    b=$(basename "$f" .exe); cp "$f" "$S/$b-unsigned.exe"; args+=("$S/$b-unsigned.exe" "$f")
done
/work/target/release/transom-testsign "$S/pki" "${args[@]}"
install -m644 "$S/wintest-unsigned.exe" "$S/tripwire-unsigned.exe" "$T/win/tests/"
python3 - "$T/win/tests/wintest.exe" "$T/win/tests/wintest-tampered.exe" "$S/wintest-unsigned.exe" "$T/win/tests/wintest-bad.exe" "$T/win/tests/known-bad.sha256" <<'EOF2'
import hashlib, sys
signed, tampered, unsigned, bad, listfile = sys.argv[1:]
d = bytearray(open(signed, "rb").read()); d[0x450] ^= 0xff; open(tampered, "wb").write(d)
d = bytearray(open(unsigned, "rb").read()); d[0x4e] ^= 0x20; open(bad, "wb").write(d)
# The list's form: sorted 32-byte SHA-256 hashes (transom-trust's lists.rs).
hashes = sorted({hashlib.sha256(bytes(d)).digest(), hashlib.sha256(b"another harmful program").digest()})
open(listfile, "wb").write(b"".join(hashes))
EOF2
mkdir -p "$T/win/config"
printf '; The test disk trusts its test root (docs/security.md, Testing).\n[security]\ntrusted_publishers = sha256:%s\n' "$(cat "$S/pki/fingerprint.txt")" > "$T/win/config/system.ini"
# Wine prefixes need room (the file is sparse).
disk test-win "$T/win" 1G

# A limited account with the Windows test programs (tests/vm/limited-exec.ini);
# the first-run check off, so Wintest installs as a normal program.
mkdir -p "$T/limwin/config" "$T/limwin/tests"
cp "$T/limited/config/"* "$T/limwin/config/"
printf '[security]\ncheck_programs = no\n' > "$T/limwin/config/system.ini"
install -m644 "$T/win/tests/wintest.exe" "$T/win/tests/wintest32.exe" "$T/limwin/tests/"
disk test-limited-win "$T/limwin" 512M

# A BitLocker volume (tests/vm/drives-bitlocker.ini): one of cryptsetup's own
# test images (AES-XTS 128, the password "anaconda" and a recovery
# key: cryptsetup's tests/bitlk-images.tar.xz, images.conf), from the
# cryptsetup source the build has fetched.
B=$(ls /work/cache/sources/cryptsetup-*.tar.xz | sort -V | tail -1)
rm -rf "$T/bitlk" && mkdir -p "$T/bitlk"
tar -xJf "$B" -C "$T/bitlk" --wildcards '*/tests/bitlk-images.tar.xz'
tar -xJf "$T"/bitlk/*/tests/bitlk-images.tar.xz -C "$T/bitlk" bitlk-images/bitlk-aes-xts-128.img
mv "$T/bitlk/bitlk-images/bitlk-aes-xts-128.img" /work/out/test-bitlocker.img
rm -rf "$T/bitlk"
# The image's encrypted data was left out when cryptsetup packed it (only
# what unlocking needs is real), so the test first writes this NTFS volume,
# the same size, through the unlocked volume: hello.txt in it.
rm -f /work/out/test-bitlocker-ntfs.img
truncate -s 104857600 /work/out/test-bitlocker-ntfs.img
mkntfs -q -F -Q -L LOCKEDDATA /work/out/test-bitlocker-ntfs.img 2>/dev/null
ntfsfix -d /work/out/test-bitlocker-ntfs.img >/dev/null
echo "inside BitLocker" > "$T/bitlk-hello.txt"
ntfscp -q /work/out/test-bitlocker-ntfs.img "$T/bitlk-hello.txt" hello.txt

# The Wi-Fi tests' disk: hostapd and its access points (make-wifi-disk.sh).
bash /src/tests/vm/make-wifi-disk.sh

/work/target/release/tbuild image live --tamper=1030
/work/target/release/tbuild image live --tamper=50%
