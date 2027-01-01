#!/bin/sh
# The parts of the tests that need Linux, iris or QEMU. The fast check covers the rest of a pull request.
set -eux
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
# With and without iris linked.
cargo clippy --locked -p origami-iris --all-targets -- -D warnings
cargo clippy --locked -p origami-iris --features runner --all-targets -- -D warnings
# Replays the Instigator transcripts.
cargo test --locked
# The engine contract suite against iris.
cargo test --locked --features iris --test iris --test iris_ports
cargo test --locked -p origami-iris --features runner
# Starts every preset on the pinned QEMU.
cargo xtask test --only runtime
# With Rust, which ci/scripts.sh leaves out.
python3 -m unittest discover -s build/tests -p 'test_*.py' -v
