#!/bin/sh
# Check that the crates the Windows app uses compile for it. iris itself needs MSVC: its CHD library has no MinGW build.
set -eux
cargo check --locked --all-targets --target x86_64-pc-windows-gnu -p origami-iris -p origami-display-producer
cargo check --locked -p origami-gui --target x86_64-pc-windows-gnu
.github/scripts/check-ghostty-pin.sh
