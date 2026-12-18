#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/.."
: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to an installed Android NDK}"
case "$(uname -s)" in
  Linux) host=linux-x86_64 ;;
  Darwin) host=darwin-x86_64 ;;
  *) printf '%s\n' 'Use build-rust-android.ps1 on Windows.' >&2; exit 1 ;;
esac
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host/bin/clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS='-Clink-arg=--target=aarch64-linux-android29 -Clink-arg=-Wl,-z,max-page-size=16384'
cargo build --locked -p toolin-ffi --lib --release --target aarch64-linux-android
lib="${CARGO_TARGET_DIR:-target}/aarch64-linux-android/release/libtoolin_ffi.so"
cargo run --locked -p toolin-ffi --features bindgen --bin toolin-bindgen -- generate --library "$lib" --language kotlin --config crates/toolin-ffi/uniffi.toml --out-dir android-app/app/src/main/java --metadata-no-deps --no-format
cp -- "$lib" android-app/app/src/main/jniLibs/arm64-v8a/libtoolin_ffi.so
