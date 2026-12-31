#!/bin/sh
# Download the locked dependencies. Cargo tries a git dependency once, and GitHub sometimes cuts it off.
for try in 1 2 3; do
  cargo fetch --locked && exit
  echo "cargo fetch failed, try $try of 3" >&2
  sleep 10
done
exit 1
