#!/bin/bash
# Start both programs from the universal macOS packages in a directory, and a machine in the app: build/sign/macos-start.sh DIR
set -euo pipefail
# A path with a space, as a user's home may have.
root=$(mktemp -d "${RUNNER_TEMP:?}/origami start.XXXXXX")
# The app, its QEMU and the runner all have this unique name in their command lines.
tag=${root##*/}
trap 'pkill -9 -f "$tag" || true; rm -rf "$root"' EXIT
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

# The app hands QEMU its display socket, which the command does not, so only a start in the app counts.
app=$root/Origami.app/Contents/MacOS
log=$root/steps.jsonl
mkdir "$root/machines"
create() {
    for try in 1 2 3; do
        # macOS has no timeout(1).
        (cd "$root/machines" && perl -e 'alarm shift; exec @ARGV' 60 "$app/origami" create "$1" --preset "$2") && return
        rm -rf "${root:?}/machines/$1"
        [ "$try" = 3 ] || sleep 10
    done
    echo "::error::could not create the machine; check its PROM download above" >&2
    exit 1
}
create octane2 octane2-vpro
"$app/OrigamiApp" --selftest "$root/machines" "$root/selftest" > "$log" &
pid=$!
end=$((SECONDS + ${ORIGAMI_START_SECONDS:-240}))
# The self-test's later steps judge pictures, so it is stopped once the machine is up.
while kill -0 "$pid" 2>/dev/null && ! grep -q '"step":"emulator-up-by-event"' "$log" && [ "$SECONDS" -lt "$end" ]; do
    sleep 1
done
passed() { grep "\"step\":\"$1\"" "$log" | grep -q '"ok":true'; }
# Still there a moment later: a QEMU that ends at once does not count.
sleep 2
if ! { passed start-returns && passed emulator-up-by-event && pgrep -f "$tag.*qemu-system-mips64" > /dev/null; }; then
    cat "$log"
    tail -n 40 "$root"/machines/octane2/logs/* || true
    echo "::error::the packaged app did not start a machine" >&2
    exit 1
fi
grep -E '"step":"(start-returns|emulator-up-by-event)"' "$log"
kill "$pid" 2>/dev/null || true

# Iris runs in the command itself, which is not signed to generate code as QEMU is.
create indy indy
indy_runs() {
    "$app/origami" run -d -m "$root/machines/indy" || return 1
    sleep "${ORIGAMI_UP_SECONDS:-10}"
    "$app/origami" ps --json | jq -e 'any(.[]; .state == "running" and (.dir | endswith("/indy")))' > /dev/null
}
indy_runs || {
    tail -n 40 "$root"/machines/indy/logs/* || true
    echo "::error::the packaged app did not keep an Indy running" >&2
    exit 1
}
"$app/origami" stop -m "$root/machines/indy"
