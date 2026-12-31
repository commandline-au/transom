#!/usr/bin/env bash
# Takes the install guide's pictures (tests/vm/manual/install-screenshots.ini)
# from the live ISO in the build area and copies them into
# docs/screenshots/install, then rebuilds the manual and copies it to docs/index.html.
set -euo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${TRANSOM_WORK:-$HOME/transom-work}"
"$REPO/tools/tb" test tests/vm/manual/install-screenshots.ini
mkdir -p "$REPO/docs/screenshots/install"
for f in "$WORK"/tests/install-screenshots/[0-9][0-9]-*.png; do
    cp "$f" "$REPO/docs/screenshots/install/"
done
"$REPO/tools/tb" manual
cp "$WORK/out/index.html" "$REPO/docs/index.html"
ls -l "$REPO/docs/screenshots/install"
