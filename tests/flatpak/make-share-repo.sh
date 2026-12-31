#!/bin/sh
# Builds a Flatpak app that shares the screen, for tests/vm/flatpak-share.ini
# (no internet: a Flathub OBS or Chromium is hundreds of megabytes). Its
# runtime is Transom's own programs with the libraries they need:
# transom-desktop (for its screencast-probe, which asks the ScreenCast
# portal as Chromium does and reads the stream through the PipeWire
# connection the portal hands it), PipeWire's pw-cli with its modules and
# plugins, and a shell. The app is org.transom.ShareTest, named "Share
# Test" in its desktop file, so the picker names it.
#
#   make-share-repo.sh [FOLDER]    (default /tmp/fps; the repository is FOLDER/repo)
set -e
R=${1:-/tmp/fps}
rm -rf "$R"
mkdir -p "$R/rt/usr/bin" "$R/rt/usr/lib" "$R/rt/usr/lib64" "$R/rt/usr/share" "$R/app/files/bin" "$R/app/export/share/applications"
libs() {
    for l in $(ldd "$1" | grep -o '/[^ ]*'); do [ -e "$R/rt/usr/lib/$(basename "$l")" ] || cp -L "$l" "$R/rt/usr/lib/"; done
}
for b in bash cat grep sed head sleep ls timeout transom-desktop pw-cli; do
    cp -L /usr/bin/$b "$R/rt/usr/bin/"
    libs /usr/bin/$b
done
ln -s bash "$R/rt/usr/bin/sh"
# PipeWire's client side: its modules, SPA plugins and client.conf.
cp -a /usr/lib/pipewire-0.3 /usr/lib/spa-0.2 "$R/rt/usr/lib/"
cp -a /usr/share/pipewire "$R/rt/usr/share/"
for m in "$R"/rt/usr/lib/pipewire-0.3/*.so "$R"/rt/usr/lib/spa-0.2/*/*.so; do libs "$m" 2>/dev/null || true; done
cp "$R"/rt/usr/lib/ld-linux-x86-64.so.2 "$R/rt/usr/lib64/"
printf '[Runtime]\nname=org.transom.ShareRuntime\nruntime=org.transom.ShareRuntime/x86_64/test\nsdk=org.transom.ShareRuntime/x86_64/test\n' > "$R/rt/metadata"
# share [SECONDS]: shares through the portal (the picker asks), printing
# the probe's lines; nodes: what the app's own PipeWire connection
# (Flatpak's pipewire-0, not the portal's) lists.
cat > "$R/app/files/bin/share" <<'EOS'
#!/bin/sh
exec transom-desktop screencast-probe --seconds "${1:-30}"
EOS
cat > "$R/app/files/bin/nodes" <<'EOS'
#!/bin/sh
[ -e "$XDG_RUNTIME_DIR/pipewire-0" ] && echo FP-PW-SOCKET-THERE || echo FP-PW-SOCKET-ABSENT
timeout 10 pw-cli ls Node > /tmp/nodes.txt 2>&1
grep -E 'media.class|node.name' /tmp/nodes.txt | sed 's/^/FP-NODE /'
grep -v -E '^\s|^$' /tmp/nodes.txt | grep -v -E '^\s*id ' | head -n 3 | sed 's/^/FP-SAID /'
echo FP-NODES-DONE
EOS
chmod +x "$R/app/files/bin/share" "$R/app/files/bin/nodes"
printf '[Desktop Entry]\nType=Application\nName=Share Test\nExec=share\n' > "$R/app/export/share/applications/org.transom.ShareTest.desktop"
printf '[Application]\nname=org.transom.ShareTest\nruntime=org.transom.ShareRuntime/x86_64/test\nsdk=org.transom.ShareRuntime/x86_64/test\ncommand=share\n\n[Context]\nsockets=wayland;pulseaudio;\n' > "$R/app/metadata"
flatpak build-export --runtime --files=usr "$R/repo" "$R/rt" test > /dev/null
flatpak build-export "$R/repo" "$R/app" test > /dev/null
flatpak build-update-repo "$R/repo" > /dev/null
echo SHARE-REPO-READY
