#!/bin/sh
# Runs the instrumented tests of the APKs that the android-apk target built, all in one process.
# The nightly app-android.yml also runs each class alone.
set -eu
. ci/android-env.sh
export ANDROID_SERIAL=emulator-5554 ADB_STALL_DIR="$CI_REPORTS"
mkdir -p "$ANDROID_AVD_HOME" apps/android/app/build/outputs
cp -r "$CI_IN/android-apk/apk" apps/android/app/build/outputs/
DEADLINE_SECONDS=1080 NO_FILE_PICKER=1 \
  apps/android/ci/instrumented-emulator.sh origami-itest-phone 1080 2400 420 5554 \
  || { cp "$ANDROID_AVD_HOME"/*.log "$CI_REPORTS"; exit 1; }
DEADLINE_SECONDS=2700 TOGETHER_ONLY=1 apps/android/ci/instrumented-run.sh "$CI_REPORTS" \
  || { apps/android/ci/instrumented-evidence.sh "$CI_REPORTS" "the tests failed"; exit 1; }
