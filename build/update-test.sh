#!/bin/bash
# Update from one app package to another with machines already made: build/update-test.sh PREVIOUS NEW
set -euo pipefail
# A path with a space, as a user's home may have.
root=$(mktemp -d "${RUNNER_TEMP:?}/origami update.XXXXXX")
# Each machine's QEMU or runner has this unique name in its command line.
trap 'pkill -9 -f "${root##*/}" || true; rm -rf "$root"' EXIT
machines="octane2-vpro o2 indy"

# Put the package's command in $cli.
unpack() {
    mkdir "$root/$1"
    case $2 in
        *.zip) ditto -x -k "$2" "$root/$1"; cli=$root/$1/Origami.app/Contents/MacOS/origami ;;
        *) tar -xzf "$2" -C "$root/$1" --strip-components 1; cli=$root/$1/bin/origami ;;
    esac
    "$cli" --version
}
fail() {
    echo "$1" >&2
    tail -n 20 "$root"/machines/*/logs/* >&2 || true
    exit 1
}
create() {
    for try in 1 2 3; do
        "$cli" create "$root/machines/$1" --preset "$1" && return
        rm -rf "${root:?}/machines/$1"
        sleep "$((try * 5))"
    done
    fail "could not create $1; check its PROM download above"
}
# Start the machines together, and see them all still running a moment later.
cycle() {
    for m in "$@"; do "$cli" run -d -m "$root/machines/$m" || fail "$m did not start"; done
    sleep "${ORIGAMI_UP_SECONDS:-10}"
    running=$("$cli" ps --json | jq -r '.[] | select(.state == "running") | .dir | split("/") | last')
    for m in "$@"; do
        grep -qx "$m" <<< "$running" || fail "$m is not running"
        "$cli" stop -m "$root/machines/$m" || fail "$m did not stop"
    done
}

make_and_run() {
    mkdir "$root/machines"
    for m in $machines; do create "$m"; done
    # shellcheck disable=SC2086
    cycle $machines
}

echo "== the previous release makes and runs the machines"
# A fault of its own must not block the release that fixes it, so then the new one makes them.
if (unpack previous "$1" && make_and_run); then made=yes; else
    made=
    echo "::warning::the last release could not make and run the machines, so the update was not tested"
    pkill -9 -f "${root##*/}" || true
    rm -rf "$root/machines"
fi

echo "== the new one runs them, also with a disk added"
unpack new "$2"
# The previous package is gone, as after a real update.
rm -rf "$root/previous"
if [ -n "$made" ]; then
    # shellcheck disable=SC2086
    cycle $machines
else
    make_and_run
fi
for m in $machines; do "$cli" drive create -m "$root/machines/$m" 4096 || fail "no new disk for $m"; done
# shellcheck disable=SC2086
cycle $machines
echo "update test passed"
