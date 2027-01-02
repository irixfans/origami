#!/bin/sh
# Cross-builds what the Windows app needs from Rust, on the fake engine, for the windows target.
set -eux
export CARGO_PROFILE_DEV_DEBUG=0
target=x86_64-pc-windows-gnu
(cd apps/windows/native && cargo build --locked --release --target $target)
cargo build --locked --release --target $target -p origami-ffi --features fake
mkdir -p target/tools "$CI_OUT/native-out" "$CI_OUT/stills"
ln -sfn /opt/uniffi-bindgen-cs-* target/tools/
cargo xtask bindings csharp --library target/$target/release/origami_ffi.dll --out "$CI_OUT/Generated"
cp target/$target/release/origami_ffi.dll apps/windows/native/target/$target/release/origami_present.dll "$CI_OUT/native-out/"
cp -r resources/identity/stills/*/ "$CI_OUT/stills/"

# The release's Windows runner has iris linked and is built with these flags, though with an older Rust and MinGW.
if [ -z "${CI_BASE_SHA:-}" ]; then
  mkdir -p "$CI_WORK/static"
  for l in stdc++ winpthread; do
    ln -sf "$(x86_64-w64-mingw32-g++-posix -print-file-name=lib$l.a)" "$CI_WORK/static/lib$l.a"
  done
  # As in build.yml's app-windows-native.
  LIBCHDMAN_FORCE_SOURCE=1 \
    CFLAGS_x86_64_pc_windows_gnu='-D_FILE_OFFSET_BITS=64 -DHAVE_FSEEKO=1' \
    CXXFLAGS_x86_64_pc_windows_gnu='-D_FILE_OFFSET_BITS=64 -DHAVE_FSEEKO=1' \
    CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix \
    CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-g++-posix \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-L native=$CI_WORK/static -C link-arg=-static-libgcc" \
    cargo build --locked --release --target $target --features iris --bin origami
  cp target/$target/release/origami.exe "$CI_OUT/"
fi
