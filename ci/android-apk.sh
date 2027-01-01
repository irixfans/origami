#!/bin/sh
# Builds the app with the fake engine, runs its JVM tests and hands the test APKs to the android target.
set -eu
. ci/android-env.sh
apps/android/ci/instrumented-stage.sh "$CI_WORK/native"
cd apps/android
./gradlew --no-daemon --offline -Pkotlin.compiler.execution.strategy=in-process -PorigamiArtifacts="$CI_WORK/native" \
  :app:testDebugUnitTest :app:assembleDebug :app:assembleDebugAndroidTest
cp -r app/build/outputs/apk "$CI_OUT/apk"
# The notices name every Rust crate and Maven library the APK links. They need the release classpath's POMs.
./gradlew --no-daemon --offline :app:dependencies --configuration releaseRuntimeClasspath >/dev/null
cd ../..
cargo test --locked -p xtask -- --ignored the_android_notices
