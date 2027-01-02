#!/bin/sh
# Build the Mac app on the fake engine.
set -eu
export GHOSTTY_SOURCE_DIR="$CI_WORK/ghostty" PATH="$(brew --prefix zig@0.15)/bin:$PATH"
APP_OUT="$CI_WORK/Origami.app" ORIGAMI_FFI_FEATURES=fake apps/macos/build.sh
