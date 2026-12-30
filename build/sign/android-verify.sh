#!/bin/bash
# Check a signed APK against android-previous.sh's download and print its receipt. It builds
# xtask, so it must never see the keystore: only ANDROID_CERT_SHA256 comes in.
set -euo pipefail
: "${RUNNER_TEMP:?}" "${ANDROID_HOME:?}" "${ANDROID_CERT_SHA256:?}"
apk=$1
args=(--cert "$ANDROID_CERT_SHA256" --unsigned "$RUNNER_TEMP/origami-unsigned.apk")
for file in "$RUNNER_TEMP/previous"/*.apk; do
    [ ! -e "$file" ] || args+=(--previous "$file")
done
cargo xtask verify-apk "$apk" "${args[@]}"
