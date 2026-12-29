#!/bin/sh
# Print the text of VERSION's release page: which file in DIR to download, then its CHANGELOG.md section.
# usage: release-page.sh VERSION DIR [CHANGELOG]
set -eu
version=$1 dir=$2
shift 2
notes=$("$(dirname "$0")/release-notes.sh" "$version" "$@")

# file SUFFIX: the asset's name in backquotes, or nothing when this release has no such file.
file() { [ ! -f "$dir/origami-$version-$1" ] || printf '`origami-%s-%s`' "$version" "$1"; }

# line PLATFORM SUFFIX [ARM-LABEL ARM-SUFFIX]
line() {
  main=$(file "$2") arm=
  [ $# -lt 4 ] || arm=$(file "$4")
  if [ -n "$main" ]; then
    echo "- $1: $main${arm:+ ($3: $arm)}"
  elif [ -n "$arm" ]; then
    echo "- $1 ($3): $arm"
  fi
}

cat <<'TEXT'
Origami runs emulated Silicon Graphics (SGI) computers. You don't need SGI hardware.

**Download one file** (under Assets, below these notes). You don't need the others.
TEXT
line 'Windows PC' windows-x86_64-setup.exe 'only if Windows says ARM-based' windows-arm64-setup.exe
line 'Mac with macOS 15 or newer' macos-universal.zip
line 'Linux (tried on Ubuntu 24.04)' linux-x86_64.tar.gz Arm linux-arm64.tar.gz
line 'Android 11 or newer, 64-bit Arm' android-arm64.apk
cat <<'TEXT'

**First:** open Origami, choose New machine, pick a machine with a ready-made disk, press Create, then Start. New machine says how to sign in, under the disk.

## What's new
TEXT
printf '%s\n' "$notes"
