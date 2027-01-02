#!/bin/sh
# Builds the Linux app and runs its scenarios, or only those that a pull request can affect.
set -eu
export CARGO_PROFILE_DEV_DEBUG=0 NO_CHECKS=1
if [ -n "${CI_BASE_SHA:-}" ]; then
  ONLY=$(python3 crates/origami-gtk/ci/pick.py "$CI_BASE_SHA")
  export ONLY
fi
echo "sessions: ${ONLY:-all}"
S=$CI_WORK/gtk
bash crates/origami-gtk/ci/native.sh "$S" && exit
# betterci keeps what is in CI_REPORTS, up to 100 MB. Every session's pictures would be more.
if [ -e "$S/failed" ]; then
  while read -r name; do cp -r "$S/out/$name" "$S/out/$name.log" "$CI_REPORTS" || true; done < "$S/failed"
fi
exit 1
