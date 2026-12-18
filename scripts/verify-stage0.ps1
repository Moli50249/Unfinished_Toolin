#Requires -Version 5.1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Assert-ProjectFile([string] $RelativePath) {
    $path = Join-Path $root $RelativePath
    if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or
        (Get-Item -LiteralPath $path).Length -eq 0) {
        throw "Missing or empty file: $RelativePath"
    }
}

$docs = @(
    'architecture', 'protocol-v1', 'repo-structure', 'ui-spec',
    'install-windows', 'install-android', 'tailscale-guide', 'api-key-guide',
    'compatibility-matrix'
)
foreach ($doc in $docs) { Assert-ProjectFile "docs/$doc.md" }

$crates = @('core', 'protocol', 'crypto', 'sync', 'bridge', 'ffi')
foreach ($crate in $crates) {
    $entry = if ($crate -eq 'bridge') { 'main.rs' } else { 'lib.rs' }
    Assert-ProjectFile "crates/toolin-$crate/Cargo.toml"
    Assert-ProjectFile "crates/toolin-$crate/src/$entry"
}

$projectFiles = @(
    'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'codex-plugin/plugin.json',
    'android-app/settings.gradle.kts', 'android-app/build.gradle.kts',
    'android-app/gradle.properties', 'android-app/gradlew', 'android-app/gradlew.bat',
    'android-app/gradle/wrapper/gradle-wrapper.properties',
    'android-app/gradle/wrapper/gradle-wrapper.jar', 'android-app/app/build.gradle.kts',
    'android-app/app/src/main/AndroidManifest.xml',
    'android-app/app/src/main/java/com/toolin/app/MainActivity.kt',
    'android-app/app/src/main/res/values/strings.xml',
    'android-app/app/src/main/res/values/themes.xml'
)
foreach ($file in $projectFiles) { Assert-ProjectFile $file }

$testDirs = @('protocol', 'crypto', 'sync', 'bridge-integration', 'android-ui')
foreach ($dir in $testDirs) {
    if (-not (Test-Path -LiteralPath (Join-Path $root "tests/$dir") -PathType Container)) {
        throw "Missing test directory: tests/$dir"
    }
}

$plugin = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $root 'codex-plugin/plugin.json') | ConvertFrom-Json
if ($plugin.name -cne 'toolin' -or $plugin.version -notmatch '^\d+\.\d+\.\d+$' -or -not $plugin.description) {
    throw 'Unexpected Codex plugin manifest metadata.'
}

[xml] $android = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $root 'android-app/app/src/main/AndroidManifest.xml')
$ns = [System.Xml.XmlNamespaceManager]::new($android.NameTable)
$ns.AddNamespace('android', 'http://schemas.android.com/apk/res/android')
$launcher = $android.SelectSingleNode(
    '/manifest/application/activity[@android:name=".MainActivity" and @android:exported="true"]/intent-filter[action/@android:name="android.intent.action.MAIN" and category/@android:name="android.intent.category.LAUNCHER"]',
    $ns
)
if (-not $launcher) {
    throw 'Android Manifest must declare MainActivity as a launcher.'
}

Write-Output "Stage 0 layout OK: $($docs.Count) baseline documents, $($crates.Count) Rust crates, Android and Codex scaffolds."
