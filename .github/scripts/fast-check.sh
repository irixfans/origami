#!/usr/bin/env bash
# Formatting, the Android cfg guard, lints and the default tests, for a Mac that keeps its files between jobs.
# The sources and the build stay at fixed paths, so only what a change touches is compiled.
set -euo pipefail

nextest=0.9.154
nextest_sum=0418664e66de28e13d9e2cf8c3e0db947b2f59c6d5133c593538aef4e23f4ca8
keep="$HOME/origami-fast-check"
export CARGO_TARGET_DIR="$keep/target" CARGO_INCREMENTAL=1 CARGO_PROFILE_DEV_DEBUG=0
export PATH="$keep/bin:$HOME/.cargo/bin:$PATH"
mkdir -p "$keep/bin"

if [ "$(cargo-nextest nextest --version 2>/dev/null | awk 'NR == 1 { print $2 }')" != "$nextest" ]; then
  archive="$keep/nextest.tar.gz"
  curl --fail --silent --show-error --location --retry 5 --output "$archive" \
    "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$nextest/cargo-nextest-$nextest-universal-apple-darwin.tar.gz"
  echo "$nextest_sum  $archive" | shasum -a 256 -c -
  tar -xzf "$archive" -C "$keep/bin"
  rm "$archive"
fi

[ -d "$keep/src/.git" ] || git init -q "$keep/src"
git -C "$keep/src" fetch -q --force --tags "$GITHUB_WORKSPACE" HEAD
git -C "$keep/src" checkout -q --force --detach FETCH_HEAD
git -C "$keep/src" clean -ffdxq
cd "$keep/src"

# Cargo never deletes what an older compiler or dependency left, so those start a new build.
built_with=$({ rustc -Vv; cat Cargo.lock; } | shasum -a 256)
if [ "$(cat "$keep/built-with" 2>/dev/null)" != "$built_with" ]; then
  rm -rf "$CARGO_TARGET_DIR"
  echo "$built_with" > "$keep/built-with"
fi

cargo fmt --all --check
cargo xtask check android-cfg
cargo xtask tokens --check
cargo xtask icons --check
cargo clippy --locked --all-targets -- -D warnings
# The apps' shared library, which is not a default member. Its ghostty feature would need Zig.
cargo clippy --locked -p origami-ffi --no-default-features --features fake,qemu,render -- -D warnings
cargo nextest run --locked --no-fail-fast
cargo test --locked --doc
