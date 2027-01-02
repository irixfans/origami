#!/bin/sh
# Download what ci/android.sh needs, as it runs without a network: the emulator and its system image.
set -eu
. ci/android-env.sh
"$CI_IN/android-apk/xtask" setup android --default emulator
