#!/bin/sh
# Lints the Linux app and runs its unit tests.
set -eu
export CARGO_PROFILE_DEV_DEBUG=0 CHECKS_ONLY=1
bash crates/origami-gtk/ci/native.sh "$CI_WORK/gtk"
