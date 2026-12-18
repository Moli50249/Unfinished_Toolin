#Requires -Version 5.1
param([switch] $Install)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$android = Join-Path $root 'android-app'
$devTools = Join-Path $env:LOCALAPPDATA 'ToolinDevelopment'

if (-not (Test-Path -LiteralPath (Join-Path $android 'app/src/main/jniLibs/arm64-v8a/libtoolin_ffi.so') -PathType Leaf)) {
    throw 'Run scripts/build-rust-android.ps1 before packaging or installing Toolin.'
}

if (-not $env:JAVA_HOME -and -not (Get-Command java -ErrorAction SilentlyContinue)) {
    $javaDir = Join-Path $devTools 'java'
    if (Test-Path -LiteralPath $javaDir) {
        $env:JAVA_HOME = Get-ChildItem -LiteralPath $javaDir -Directory -Filter 'jdk-17*' |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'bin/java.exe') } |
            Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
    }
}
if (-not $env:ANDROID_HOME -and -not $env:ANDROID_SDK_ROOT -and
    -not (Test-Path -LiteralPath (Join-Path $android 'local.properties'))) {
    foreach ($candidate in @((Join-Path $env:LOCALAPPDATA 'Android/Sdk'), (Join-Path $devTools 'sdk'))) {
        if (Test-Path -LiteralPath (Join-Path $candidate 'platforms/android-36/android.jar')) {
            $env:ANDROID_HOME = $candidate
            break
        }
    }
}
if (-not $env:GRADLE_USER_HOME -and (Test-Path -LiteralPath (Join-Path $devTools 'gradle'))) {
    $env:GRADLE_USER_HOME = Join-Path $devTools 'gradle'
}

$tasks = if ($Install) { @(':app:installDebug') } else { @(':app:testDebugUnitTest', ':app:lintDebug', ':app:assembleDebug') }
& (Join-Path $android 'gradlew.bat') -p $android @tasks
exit $LASTEXITCODE
