#!/bin/bash
# Remove what macos-keychain.sh made, and fail if any is left. Safe to run when it did not run.
kc=${SIGN_KEYCHAIN:-$RUNNER_TEMP/origami-signing.keychain-db}
security delete-keychain "$kc" 2>/dev/null || true
rm -f "$RUNNER_TEMP"/AuthKey_*.p8 "$RUNNER_TEMP/origami-cert.p12"
for f in "$kc" "$RUNNER_TEMP"/AuthKey_*.p8 "$RUNNER_TEMP/origami-cert.p12"; do
    [ ! -e "$f" ] || { echo "::error::$f is still here" >&2; exit 1; }
done
