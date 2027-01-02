#!/bin/bash
# The Forgejo job's steps, run directly as root in a Debian trixie (or newer)
# container: install packages and Rust, lint, build, unit-test, fetch the pinned
# QEMU runtime and run the scenarios on lavapipe under Xvfb, then the pointer
# scenario under sway. The job's runner has no podman, which is why this
# exists beside linux.sh.
#
# usage: native.sh SCRATCH [scenario...]     (default: first-light settings popout)
# The build needs zig 0.15 on PATH; the jobs install it first.
#
# SHOTS_ONLY=1 skips the lint, the unit tests and the pointer scenario: the
# screenshots workflow wants the build and the named scenario alone.
# ONLY="NAME..." runs just those sessions, which pick.py chooses for a pull request.
# SESSIONS=N runs N sessions at once (8). CHECKS_ONLY=1 runs just the lint and the unit
# tests, and NO_CHECKS=1 everything but those.
set -eu
S=$(mkdir -p "$1" && cd "$1" && pwd); shift
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
SCEN=${*:-first-light settings settings-twice engines modules layout upgrade popout sidebar diagnostics console headless hidpi forms new-machine-return model-line remove shortcuts empty drops row-state cards captures-misc captures-alerts captures-saving captures-leftrunning iris-left-running restore no-drawing stopped keys library-close install hinv versions stop-captured late-resize capture-refused downloaded-prom crash-report start-error}
mkdir -p "$S/cache" "$S/work" "$S/out"
CHECKS=1
[ -z "${SHOTS_ONLY:-}${NO_CHECKS:-}" ] || CHECKS=

# The tools image already has them.
if ! dpkg -s $(grep -v '^#' "$HERE/packages.txt") >/dev/null 2>&1; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update
  apt-get install -y --no-install-recommends $(grep -v '^#' "$HERE/packages.txt")
fi
checks() {
  cargo clippy --locked -p origami-gtk --features iris --all-targets -- -D warnings &&
  cargo test --locked -p origami-gtk -p origami-terminal &&
  # The renderer's GPU tests, on lavapipe; elsewhere they skip without an adapter.
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json ORIGAMI_REQUIRE_GPU=1 cargo test --locked -p origami-render
}
if ! command -v cargo >/dev/null 2>&1; then
  curl --fail --show-error --silent --proto '=https' --tlsv1.2 https://sh.rustup.rs -o "$S/rustup-init.sh"
  sh "$S/rustup-init.sh" -y --profile minimal --component clippy --default-toolchain stable
  PATH="$HOME/.cargo/bin:$PATH"
fi
export CARGO_TARGET_DIR="$S/target"
cd "$ROOT"
# The app embeds the machine pictures, which xtask makes from the pinned archive.
cargo xtask stills
if [ -n "${CHECKS_ONLY:-}" ]; then checks; exit; fi
# The checks build in target/debug and the app in target/release, so the two run side by side.
checks=
if [ -n "$CHECKS" ]; then checks >"$S/checks.log" 2>&1 & checks=$!; fi
# iris is hosted by the origami runner, so both are built with it. One command builds vptr too:
# on its own it has other features, and the core is compiled again for them.
cargo build --locked --release -p origami-gtk -p origami --features origami-gtk/iris,origami-gtk/selftest,origami-gtk/test-tools,origami/iris
if [ -n "$checks" ]; then
  wait "$checks" || { cat "$S/checks.log"; exit 1; }
  cat "$S/checks.log"
fi
cargo xtask runtime --platform linux-x86_64
rm -rf "$S/rt" && mkdir -p "$S/rt"
cp -rL "$S/target/runtime/linux-x86_64/tree/libexec" "$S/target/runtime/linux-x86_64/tree/share" "$S/rt/"

ALL="$SCEN hidpi-2x behaviour behaviour-2x hidpi-sway-1.25x sharp-sway-1.5x sharp-sway-1.25x hidpi-sway-2x pointer-sway"
[ -z "${ONLY:-}" ] || ALL=$ONLY

rm -rf "$S/queue"; mkdir -p "$S/queue"
display=200
run() { # NAME MODE SCENARIO: queue a session with the settings it is called with
  case " $ALL " in *" $1 "*) ;; *) return 0 ;; esac
  display=$((display + 1))
  for v in GDK_SCALE XVFB_SCREEN SWAY_OUTPUT SWAY_FULLSCREEN; do
    eval "x=\${$v:-}"
    [ -z "$x" ] || echo "export $v='$x'"
  done > "$S/queue/$1"
  echo "XDISPLAY=$display session $1 $2 $3" >> "$S/queue/$1"
}
session() { # NAME MODE SCENARIO
  name=$1
  rm -rf "$S/work/$name" "$S/out/$name"
  mkdir -p "$S/work/$name" "$S/out/$name"
  set -- sh "$HERE/session.sh" "$S/out/$name" "$2" "$3"
  # Its own /dev/shm: a container's 64 MB can't hold the pictures of eight. The docs run one
  # session, in a container that may not mount.
  [ -n "${SHOTS_ONLY:-}" ] || set -- unshare -rm sh -c 'mount -t tmpfs tmpfs /dev/shm && exec "$@"' sh "$@"
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json GTK_A11Y=none RUST_BACKTRACE=1 \
  APP="$S/target/release/origami-gtk" VPTR="$S/target/release/vptr" WORK="$S/work/$name" \
  ORIGAMI_BIN="$S/target/release/origami" ORIGAMI_RUNTIME_DIR="$S/rt/libexec/origami" ORIGAMI_CACHE_DIR="$S/cache" \
    "$@"
}
for sc in $SCEN; do run "$sc" x11 "$sc"; done
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || GDK_SCALE=2 XVFB_SCREEN=3200x2600 run hidpi-2x x11 hidpi
# The behaviour table at 1x and 2x, on a screen big enough for its larger rows.
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || XVFB_SCREEN=3200x2400 run behaviour x11 behaviour
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || GDK_SCALE=2 XVFB_SCREEN=4200x3000 run behaviour-2x x11 behaviour
# Fractional display scales under sway: Fit resized once at device resolution, then Actual Size fullscreen on an output
# sized so the view is a device pixel or two over the picture (885x683 logical at 1.5, 1028x821 at 1.25).
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || (SWAY_OUTPUT="resolution 2400x1500 scale 1.25" run hidpi-sway-1.25x sway hidpi)
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || (SWAY_FULLSCREEN=1 SWAY_OUTPUT="resolution 1701x1125 scale 1.5" run sharp-sway-1.5x sway sharp)
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || (SWAY_FULLSCREEN=1 SWAY_OUTPUT="resolution 1635x1110 scale 1.25" run sharp-sway-1.25x sway sharp)
# Scale 2 under sway, sized so Fit comes out at exactly two device pixels per guest pixel.
[ -n "${SHOTS_ONLY:-}" ] || [ -n "${*:-}" ] || (SWAY_OUTPUT="resolution 3400x2242 scale 2" run hidpi-sway-2x sway hidpi)
[ -n "${SHOTS_ONLY:-}" ] || run pointer-sway sway pointer

start() { # NAME
  began=$(date +%s); rc=0
  (. "$S/queue/$1") > "$S/out/$1.log" 2>&1 || rc=$?
  echo "$1: exit $rc after $(($(date +%s) - began)) s"
  [ $rc -eq 0 ] || echo "$1" >> "$S/failed"
}
rm -f "$S/failed"
# The longest first, so none of them is left running alone at the end.
for name in behaviour behaviour-2x no-drawing first-light settings $(ls "$S/queue"); do
  [ -e "$S/queue/$name" ] && [ ! -e "$S/queue/$name.started" ] || continue
  touch "$S/queue/$name.started"
  while [ "$(jobs -pr | wc -l)" -ge "${SESSIONS:-8}" ]; do sleep 0.5; done
  start "$name" &
done
wait
for log in "$S"/out/*.log; do echo "== $(basename "$log" .log)"; cat "$log"; done
[ ! -e "$S/failed" ] || { echo "failed: $(tr '\n' ' ' < "$S/failed")" >&2; exit 1; }
