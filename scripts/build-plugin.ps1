#Requires -Version 5.1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo build --locked --release -p toolin-bridge
    if ($LASTEXITCODE -ne 0) { throw 'Bridge build failed.' }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $binary = (Resolve-Path -LiteralPath (Join-Path $target 'release/toolin-bridge.exe')).Path
    $supervisor = (Resolve-Path -LiteralPath (Join-Path $target 'release/toolin-supervisor-host.exe')).Path
    $manifest = Get-Content -Raw -Encoding UTF8 -LiteralPath 'codex-plugin/plugin.json' | ConvertFrom-Json
    $version = & $binary --version
    if ($LASTEXITCODE -ne 0 -or $version -cne "toolin-bridge $($manifest.version) protocol 1") { throw 'Plugin and Bridge versions differ.' }
    $staging = Join-Path ([IO.Path]::GetTempPath()) ('toolin-plugin-' + [guid]::NewGuid().ToString('N'))
    $pack = Join-Path $staging 'toolin'
    $null = New-Item -ItemType Directory -Path (Join-Path $pack 'bin')
    foreach ($item in @('plugin.json', 'skills', 'launcher')) {
        Copy-Item -LiteralPath (Join-Path 'codex-plugin' $item) -Destination $pack -Recurse
    }
    Copy-Item -LiteralPath $binary -Destination (Join-Path $pack 'bin')
    Copy-Item -LiteralPath $supervisor -Destination (Join-Path $pack 'bin')
    $dist = Join-Path $root 'dist/windows'
    $null = New-Item -ItemType Directory -Path $dist -Force
    $zip = Join-Path $dist "Toolin-Codex-Plugin-$($manifest.version).zip"
    Compress-Archive -LiteralPath $pack -DestinationPath $zip -Force
    Get-Item -LiteralPath $zip
} finally { Pop-Location }
