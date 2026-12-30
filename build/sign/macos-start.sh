#!/bin/bash
# Start both programs from the universal macOS packages in a directory: build/sign/macos-start.sh DIR
set -euo pipefail
# A path with a space, as a user's home may have.
root=$(mktemp -d "${RUNNER_TEMP:?}/origami start.XXXXXX")
trap 'rm -rf "$root"' EXIT
ditto -x -k "$1"/origami-*-macos-universal.zip "$root"
tar -xzf "$1"/origami-cli-*-macos-universal.tar.gz -C "$root"
# Both architectures: by default only this Mac's is checked.
codesign --verify --deep --strict --all-architectures "$root/Origami.app"
for exe in "$root/Origami.app/Contents/MacOS/origami" "$root"/origami-cli-*/bin/origami; do
    out=$("$exe" --version)
    echo "$out"
    # A part that did not answer is printed as "not found".
    for part in 'QEMU (' 'Iris ' 'Instigator '; do
        grep "^$part" <<< "$out" | grep -qv 'not found' || { echo "$exe: no ${part% *}" >&2; exit 1; }
    done
done
