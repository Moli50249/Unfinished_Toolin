#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/.."
if [[ ! -s android-app/app/src/main/jniLibs/arm64-v8a/libtoolin_ffi.so ]]; then
  printf '%s\n' 'Run scripts/build-rust-android.sh before packaging or installing Toolin.' >&2
  exit 1
fi
if [[ "${1:-}" == --install ]]; then
  exec bash android-app/gradlew -p android-app :app:installDebug
fi
exec bash android-app/gradlew -p android-app :app:testDebugUnitTest :app:lintDebug :app:assembleDebug
