#!/usr/bin/env bash
# All unit tests (docs/testing.md, "Unit tests"): the workspace's (tools/tb
# tools), then the compositor's and the desktop's, which need Transom's
# graphics libraries and so build in their recipes' environments. Run it
# before committing; the VM test runs don't include these.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
status=0
run() {
    local name=$1; shift
    local out; out=$("$@" 2>&1); local rc=$?
    echo "== $name"
    printf '%s\n' "$out" | grep -E 'test result|FAILED|panicked|^error' | sort | uniq -c
    if [ $rc -ne 0 ] || printf '%s\n' "$out" | grep -qE 'FAILED|panicked|^error'; then
        echo "   $name: FAILED"; status=1
    fi
}
run workspace "$REPO/tools/tb" tools
run compositor "$REPO/tools/tb" dev transom-compositor env CARGO_TARGET_DIR=/work/target-comp \
    cargo test --offline --manifest-path src/transom-compositor/Cargo.toml --lib
run desktop "$REPO/tools/tb" dev transom-desktop env CARGO_TARGET_DIR=/work/target-check \
    cargo test --offline --manifest-path src/transom-desktop/Cargo.toml
[ $status -eq 0 ] && echo "UNIT-TESTS-PASSED" || echo "UNIT-TESTS-FAILED"
exit $status
