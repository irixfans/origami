# Where the Android targets keep what their fetch scripts download. Sourced.
export CARGO_PROFILE_DEV_DEBUG=line-tables-only CARGO_TARGET_DIR="$CI_WORK/target"
export ANDROID_HOME="$CI_WORK/sdk" ANDROID_AVD_HOME="$CI_WORK/avd" GRADLE_USER_HOME="$CI_WORK/gradle"
