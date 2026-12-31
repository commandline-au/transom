#!/bin/sh
# Builds a tiny Flatpak runtime and app into a local repository, for
# tests/vm/flatpak.ini (no internet: Flathub's runtimes are hundreds of
# megabytes). The runtime is Transom's own bash, ls and cat with the
# libraries they need; the app is a script that says hello and whether it
# can see the person's Documents folder (Flatpak's sandbox: it can't).
#
#   make-repo.sh [FOLDER]    (default /tmp/fp; the repository is FOLDER/repo)
set -e
R=${1:-/tmp/fp}
rm -rf "$R"
mkdir -p "$R/rt/usr/bin" "$R/rt/usr/lib" "$R/rt/usr/lib64" "$R/app/files/bin" "$R/app/export"
for b in bash ls cat; do
    cp /usr/bin/$b "$R/rt/usr/bin/"
    for l in $(ldd /usr/bin/$b | grep -o '/[^ ]*'); do cp -L "$l" "$R/rt/usr/lib/"; done
done
ln -s bash "$R/rt/usr/bin/sh"
cp "$R"/rt/usr/lib/ld-linux-x86-64.so.2 "$R/rt/usr/lib64/"
printf '[Runtime]\nname=org.transom.TestRuntime\nruntime=org.transom.TestRuntime/x86_64/test\nsdk=org.transom.TestRuntime/x86_64/test\n' > "$R/rt/metadata"
printf '#!/bin/sh\necho HELLO-FROM-FLATPAK\nif ls "$HOME/Documents" >/dev/null 2>&1; then echo SEES-DOCUMENTS; else echo NO-DOCUMENTS; fi\n' > "$R/app/files/bin/hello"
chmod +x "$R/app/files/bin/hello"
# Its AppStream entry, from the test server (gzipped there), so the
# repository has a list of apps to search (tests/vm/software-app.ini).
mkdir -p "$R/app/files/share/app-info/xmls"
curl -sSf http://10.0.2.2:8079/flatpak/appstream.xml.gz -o "$R/app/files/share/app-info/xmls/org.transom.Hello.xml.gz" || true
printf '[Application]\nname=org.transom.Hello\nruntime=org.transom.TestRuntime/x86_64/test\nsdk=org.transom.TestRuntime/x86_64/test\ncommand=hello\n' > "$R/app/metadata"
flatpak build-export --runtime --files=usr "$R/repo" "$R/rt" test > /dev/null
flatpak build-export "$R/repo" "$R/app" test > /dev/null
flatpak build-update-repo "$R/repo" > /dev/null
echo REPO-READY
