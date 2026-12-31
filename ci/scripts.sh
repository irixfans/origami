#!/bin/sh
# Test the build and release scripts. cli.yml runs these nightly with Rust, which one of them needs.
set -eu
export PATH=/usr/bin:/bin
# All at once: most of their time is spent waiting for a deadline to pass.
printf '%s\n' build/tests/test_*.py | xargs -n 1 -P 0 python3 -m unittest
