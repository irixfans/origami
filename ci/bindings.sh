#!/bin/sh
# Build and test origami-ffi on the fake engine, and check the files generated from it.
set -eux
export CARGO_PROFILE_DEV_DEBUG=0
cargo fmt --all --check
cargo clippy --locked -p origami-core -p origami-ffi --features fake --all-targets -- -D warnings
cargo test --locked -p origami-core -p origami-ffi --features fake
crates/origami-ffi/bindings/gen-header.sh
git diff --exit-code -- crates/origami-ffi/include
cargo xtask tokens --check
cargo xtask icons --check
crates/origami-ffi/bindings/c/run.sh

mkdir -p target/tools
ln -sfn /opt/uniffi-bindgen-cs-* target/tools/
cargo xtask bindings swift --out "$CI_WORK/swift"
cargo xtask bindings csharp --out "$CI_WORK/csharp"
# Only the Platform value `android` may appear; Android's words and helpers are gated to its target.
found=$(grep -ohiE '[a-z0-9_]*android[a-z0-9_]*' "$CI_WORK"/swift/*.swift "$CI_WORK"/csharp/*.cs \
  | grep -vxi android | sort -u || true)
if [ -n "$found" ]; then echo "$found"; exit 1; fi

cargo check --locked --target x86_64-pc-windows-gnu -p origami-ffi --features fake
