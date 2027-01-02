#!/bin/sh
# Download what ci/cli.sh needs, as it runs without a network: the locked crates and the pinned QEMU.
set -eu
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
.github/scripts/cargo-fetch.sh
cargo xtask runtime --platform linux-x86_64
# The CHD library's build script downloads it, so build that crate alone. The glob is the one locked version.
cargo check --locked --features prebuilt --manifest-path "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/libchdman-rs-*/Cargo.toml
