#Requires -Version 5.1
param(
    [Parameter(Mandatory = $true)] [string] $Workspace,
    [string] $Bind = '127.0.0.1',
    [ValidateRange(1, 65535)] [int] $Port = 18945
)
$ErrorActionPreference = 'Stop'
$plugin = Split-Path -Parent $PSScriptRoot
$bridge = Join-Path $plugin 'bin/toolin-bridge.exe'
if (-not (Test-Path -LiteralPath $bridge -PathType Leaf)) { throw 'Build or extract the Toolin plugin bundle first.' }
$manifest = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $plugin 'plugin.json') | ConvertFrom-Json
$version = & $bridge --version
if ($LASTEXITCODE -ne 0 -or $version -cne "toolin-bridge $($manifest.version) protocol 1") { throw 'Incompatible Toolin Bridge version.' }
$root = (Resolve-Path -LiteralPath $Workspace).Path
& $bridge serve --workspace $root --bind $Bind --port $Port
exit $LASTEXITCODE
