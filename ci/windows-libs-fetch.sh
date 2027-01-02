#!/bin/sh
# Download what ci/windows-libs.sh needs, as it runs without a network.
set -eu
export CARGO_PROFILE_DEV_DEBUG=0
.github/scripts/cargo-fetch.sh
(cd apps/windows/native && ../../../.github/scripts/cargo-fetch.sh)
cargo xtask stills
