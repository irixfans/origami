#!/bin/sh
# Installs what ci/mac-app.sh needs on a fresh Mac. HOME is the check's own, so Rust goes there.
set -eu
rustup toolchain install stable --profile minimal
rustup default stable
# Our Mac has only the newest SDK, which Homebrew's Zig is patched for.
brew install zig@0.15
GITHUB_ENV=/dev/null .github/scripts/fetch-ghostty.sh "$CI_WORK/ghostty"
.github/scripts/cargo-fetch.sh
