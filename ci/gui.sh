#!/bin/sh
# Lint and test the shared desktop UI, which the workspace's default members leave out.
# The boot test (crates/origami-gui/tests/xvfb.rs) needs QEMU and is run by hand.
set -eux
export CARGO_PROFILE_DEV_DEBUG=0
# Only the software driver: with all of the image's, the Vulkan loader crashes when tests open devices at once.
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json ORIGAMI_REQUIRE_GPU=1
cargo clippy --locked -p origami-render -p origami-gui --all-targets -- -D warnings
cargo test --locked -p origami-render -p origami-gui
