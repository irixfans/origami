#!/bin/sh
# Download what the Linux app's checks need, as they run without a network: the locked crates, the machine
# pictures, the pinned QEMU and the PROMs.
set -eu
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR="$CI_WORK/gtk/target"
.github/scripts/cargo-fetch.sh
cargo xtask stills
cargo xtask runtime --platform linux-x86_64
ci/fetch-proms.py "$CI_WORK/gtk/cache"
# The CHD library's build script downloads it, so build that crate alone. The glob is the one locked version.
cargo check --locked --features prebuilt --manifest-path "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/libchdman-rs-*/Cargo.toml
