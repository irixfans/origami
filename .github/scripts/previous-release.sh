#!/bin/bash
# Download one file of the last published release: previous-release.sh PATTERN DIR. Needs GH_TOKEN.
set -euo pipefail
for try in 1 2 3 4; do
    rm -rf "$2"
    gh release download --repo "$GITHUB_REPOSITORY" --pattern "$1" --dir "$2" && exit
    sleep "$((try * 10))"
done
echo "::error::could not download $1 from the last release" >&2
exit 1
