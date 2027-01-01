#!/bin/sh
# Download what ci/cli.sh needs, as it runs without a network: the locked crates and the pinned QEMU.
set -eu
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
.github/scripts/cargo-fetch.sh
cargo xtask runtime --platform linux-x86_64
# libchdman-rs downloads its library as it is built. A compile error is for ci/cli.sh to report.
cargo check --locked -p origami-iris --features runner || true
