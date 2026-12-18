#Requires -Version 5.1
param([string] $NdkRoot = $env:ANDROID_NDK_HOME)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $NdkRoot) { $NdkRoot = Join-Path $env:LOCALAPPDATA 'ToolinDevelopment/android-ndk-r30' }
$linker = Join-Path $NdkRoot 'toolchains/llvm/prebuilt/windows-x86_64/bin/clang.exe'
if (-not (Test-Path -LiteralPath $linker -PathType Leaf)) { throw 'Set ANDROID_NDK_HOME to an installed Android NDK.' }
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = (Resolve-Path -LiteralPath $linker).Path
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = '-Clink-arg=--target=aarch64-linux-android29 -Clink-arg=-Wl,-z,max-page-size=16384'
Push-Location $root
try {
    cargo build --locked -p toolin-ffi --lib --release --target aarch64-linux-android
    if ($LASTEXITCODE -ne 0) { throw 'Android native library build failed.' }
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $lib = Join-Path $targetDir 'aarch64-linux-android/release/libtoolin_ffi.so'
    cargo run --locked -p toolin-ffi --features bindgen --bin toolin-bindgen -- generate --library $lib --language kotlin --config crates/toolin-ffi/uniffi.toml --out-dir android-app/app/src/main/java --metadata-no-deps --no-format
    if ($LASTEXITCODE -ne 0) { throw 'UniFFI Kotlin generation failed.' }
    Copy-Item -LiteralPath $lib -Destination 'android-app/app/src/main/jniLibs/arm64-v8a/libtoolin_ffi.so' -Force
} finally { Pop-Location }
