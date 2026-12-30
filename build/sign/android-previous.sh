#!/bin/bash
# Fetch the last release's APK, which the signed one must update, into $RUNNER_TEMP/previous; any gh error fails.
set -euo pipefail
: "${RUNNER_TEMP:?}" "${GITHUB_REPOSITORY:?}"
mkdir -p "$RUNNER_TEMP/previous"
latest=$(gh release view --repo "$GITHUB_REPOSITORY" --json tagName,assets \
    --jq '[.tagName, ([.assets[].name | select(test("^origami-.+-android-arm64[.]apk$"))] | first // "")] | @tsv')
IFS=$'\t' read -r name apk <<< "$latest"
if [ -z "$apk" ]; then
    echo "no previous APK to update: ${name:-no release} lists none"
else
    gh release download "$name" --repo "$GITHUB_REPOSITORY" --dir "$RUNNER_TEMP/previous" --pattern "$apk"
    test -f "$RUNNER_TEMP/previous/$apk"
fi
