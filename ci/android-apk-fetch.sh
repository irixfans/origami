#!/bin/sh
# Download what ci/android-apk.sh needs, as it runs without a network: crates, machine pictures, the SDK and
# the app's Maven libraries.
set -eu
. ci/android-env.sh
.github/scripts/cargo-fetch.sh
cargo xtask stills
cargo xtask setup android --default sdk
cd apps/android
# The Android plugin asks for its resource compiler only when it compiles resources.
./gradlew --no-daemon --init-script ../../ci/android-resolve.gradle :app:resolveAll :app:processDebugResources
