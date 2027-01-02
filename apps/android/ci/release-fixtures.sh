#!/bin/sh
# Download the published IP30 PROM and Octane2 IRIX 6.5.30 disk into DIR as ip30prom.bin and octane.chd, hash-checked.
# usage: release-fixtures.sh DIR
set -eu
dir=$1
repo=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
base=$(sed -n 's/^base_url = "\(.*\)"/\1/p' "$repo"/resources/proms.toml)

fetch() { # fetch URL FILE SHA256
  if [ -f "$2" ] && [ "$(sha256sum "$2" | cut -d' ' -f1)" = "$3" ]; then return; fi
  curl --fail --silent --show-error --location --proto '=https' --retry 4 --retry-all-errors --output "$2" "$1"
  printf '%s  %s\n' "$3" "$2" | sha256sum --check --quiet -
}

prom=$(awk '/^kind = "ip30-prom"/ {f=1} f && /^path/ {gsub(/.*= "|"/, ""); print; exit}' "$repo"/resources/proms.toml)
prom_sha=$(awk '/^kind = "ip30-prom"/ {f=1} f && /^sha256/ {gsub(/.*= "|"/, ""); print; exit}' "$repo"/resources/proms.toml)
fetch "$base$prom" "$dir/ip30prom.bin" "$prom_sha"
# The name changes each time the disk is rebuilt, so ask the index for it.
found=$(curl --fail --silent --show-error --proto '=https' --retry 4 --retry-all-errors "${base}disks/index.json" \
  | jq -r '[.disks[] | select(.name | startswith("irix/6.5.30/ip30-uber-"))][0] // empty | "\(.name) \(.sha256)"')
test -n "$found" || { echo "the disk index has no IRIX 6.5.30 Octane disk" >&2; exit 1; }
fetch "$base${found% *}" "$dir/octane.chd" "${found#* }"
ls -l "$dir"
