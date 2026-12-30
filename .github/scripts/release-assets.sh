#!/bin/sh
# Check the downloaded build artifacts in DIR are the ten release archives, the two Windows
# installers and the Android APK named for VERSION, then write SHA256SUMS beside them.
# usage: release-assets.sh VERSION DIR
set -eu
version=$1 dir=$2
cd "$dir"
# The thin macOS packages feed the universal ones; they are not releases.
rm -f -- *-macos-arm64.* *-macos-x86_64.*
ls
# A dirty or untagged build would be named for the commit instead, and so be missing here.
set -- origami-"$version"-macos-universal.zip origami-cli-"$version"-macos-universal.tar.gz origami-"$version"-android-arm64.apk
for arch in x86_64 arm64; do
  set -- "$@" origami-"$version"-windows-$arch-setup.exe
  for name in origami-"$version" origami-cli-"$version"; do
    set -- "$@" "$name"-linux-$arch.tar.gz "$name"-windows-$arch.zip
  done
done
for f; do [ -s "$f" ] || { echo "$f is missing or empty" >&2; exit 1; }; done
[ "$(ls | wc -l)" = $# ] || { echo "there are files that are not part of a release" >&2; exit 1; }
sha256sum -- "$@" > SHA256SUMS
sha256sum --check SHA256SUMS
