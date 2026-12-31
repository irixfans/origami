#!/bin/sh
# Lint and test the shared desktop UI, which the workspace's default members leave out.
# The boot test (crates/origami-gui/tests/xvfb.rs) needs QEMU and is run by hand.
set -eux
export CARGO_PROFILE_DEV_DEBUG=0
cargo clippy --locked -p origami-render -p origami-gui --all-targets -- -D warnings
cargo test --locked -p origami-render -p origami-gui
