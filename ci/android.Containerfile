# The tools for the Android app's checks. The Android SDK is not in it: each check's fetch script installs that.
# Node runs the workflow's own actions.
FROM docker.io/library/debian:trixie-slim
COPY apps/android/ci/rust-version /tmp/rust-version
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl git unzip xz-utils nodejs python3 openjdk-21-jdk-headless build-essential cmake clang libclang-dev pkg-config \
    libx11-6 libxext6 libxrender1 libxcb1 libpulse0 libnss3 libdrm2 libgbm1 libxcomposite1 libxdamage1 \
    libxfixes3 libxi6 libxtst6 libasound2t64 libfontconfig1 libfreetype6 libbsd0 libxkbfile1 libatomic1 \
 && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/opt/zig:$PATH GHOSTTY_SOURCE_DIR=/opt/ghostty ZIG_GLOBAL_CACHE_DIR=/opt/zig-cache
RUN curl -sSf --proto '=https' --tlsv1.2 https://sh.rustup.rs \
  | sh -s -- -y --profile minimal --component clippy --default-toolchain "$(cat /tmp/rust-version)" \
      --target aarch64-linux-android,x86_64-linux-android
RUN curl -sSfL --retry 3 -o /tmp/zig.tar.xz https://ziglang.org/download/0.15.2/zig-x86_64-linux-0.15.2.tar.xz \
 && echo "02aa270f183da276e5b5920b1dac44a63f1a49e55050ebde3aecc9eb82f93239  /tmp/zig.tar.xz" | sha256sum -c --quiet \
 && mkdir /opt/zig && tar -xJf /tmp/zig.tar.xz -C /opt/zig --strip-components=1 && rm /tmp/zig.tar.xz
COPY .github/scripts/fetch-ghostty.sh /tmp/fetch-ghostty.sh
RUN GITHUB_ENV=/dev/null sh /tmp/fetch-ghostty.sh /opt/ghostty && rm -rf /opt/ghostty/.git /tmp/fetch-ghostty.sh
# Ghostty's Zig packages, for checks that run without a network. Only configuring its build fetches them all.
RUN cd /opt/ghostty && zig build --help -Demit-lib-vt=true -Demit-xcframework=false -Dapp-runtime=none >/dev/null \
 && rm -rf .zig-cache
