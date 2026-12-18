#Requires -Version 5.1
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
param()

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$base = Join-Path $env:LOCALAPPDATA 'Toolin'
$globalDir = Join-Path $base 'global'
$settingsPath = Join-Path $globalDir 'settings.json'
$launcher = Join-Path $globalDir 'Global-Toolin.ps1'
$hostPath = Join-Path $globalDir 'toolin-supervisor-host.exe'
$market = Join-Path $base 'codex-marketplace'
$catalog = Join-Path $market '.agents/plugins/marketplace.json'
$newCatalog = Join-Path $repo 'codex-plugin/marketplace/toolin-local.json'
$taskName = 'Toolin Codex Global'

$settings = Get-Content -Raw -Encoding UTF8 -LiteralPath $settingsPath | ConvertFrom-Json
$currentCatalog = Get-Content -Raw -Encoding UTF8 -LiteralPath $catalog | ConvertFrom-Json
$manifest = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $repo 'codex-plugin/plugin.json') | ConvertFrom-Json
$task = Get-ScheduledTask -TaskName $taskName -TaskPath '\'
if ($currentCatalog.name -cne 'toolin-local' -or $currentCatalog.plugins.Count -ne 1 -or $currentCatalog.plugins[0].name -cne 'toolin' -or
    $task.Actions.Count -ne 1 -or $task.Actions[0].Execute -ine $hostPath -or $task.Actions[0].Arguments -or
    $manifest.name -cne 'toolin' -or $manifest.version -notmatch '^\d+\.\d+\.\d+$') { throw 'Unexpected Toolin installation layout.' }

$version = $manifest.version
$bundle = Join-Path $repo "dist/windows/Toolin-Codex-Plugin-$version.zip"
$release = Join-Path $market "releases/$version/toolin"
$expected = Get-Content -Raw -Encoding UTF8 -LiteralPath $newCatalog | ConvertFrom-Json
if ($expected.plugins[0].source.path -cne "./releases/$version/toolin" -or -not (Test-Path -LiteralPath $bundle -PathType Leaf)) {
    throw 'The expected Toolin bundle has not been built.'
}
if ($currentCatalog.plugins[0].source.path -ceq $expected.plugins[0].source.path) { Write-Output "Toolin $version is already installed."; return }
if (-not $PSCmdlet.ShouldProcess($settings.workspace, "Install Toolin $version and restart Bridge (the phone must pair again)")) { return }

$marketplaces = (& codex plugin marketplace list --json | ConvertFrom-Json).marketplaces
if ($LASTEXITCODE -ne 0) { throw 'Could not read Codex plugin marketplaces.' }
$existingMarketplace = $marketplaces | Where-Object { $_.name -ceq 'toolin-local' } | Select-Object -First 1
$marketWasConfigured = $null -ne $existingMarketplace
if ($marketWasConfigured -and $existingMarketplace.root -ine $market) {
    throw 'The toolin-local marketplace points to a different directory.'
}

$staging = Join-Path $env:TEMP ('toolin-release-' + [guid]::NewGuid().ToString('N'))
Expand-Archive -LiteralPath $bundle -DestinationPath $staging
$stagedRoot = Join-Path $staging 'toolin'
$staged = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $stagedRoot 'plugin.json') | ConvertFrom-Json
$stagedBridge = & (Join-Path $stagedRoot 'bin/toolin-bridge.exe') --version
if ($staged.name -cne 'toolin' -or $staged.version -cne $version -or
    $LASTEXITCODE -ne 0 -or $stagedBridge -cne "toolin-bridge $version protocol 1") {
    throw 'The extracted plugin bundle is inconsistent.'
}
$statusOutput = & powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File $launcher -Mode Status
$previous = $null
if ($LASTEXITCODE -eq 0) {
    try { $previous = ($statusOutput -join "`n") | ConvertFrom-Json } catch { $previous = $null }
}
if ($null -eq $previous) {
    $currentTask = Get-ScheduledTask -TaskName $taskName -TaskPath '\'
    $activeProcesses = @(
        Get-CimInstance Win32_Process | Where-Object {
            $_.ExecutablePath -ieq $hostPath -or $_.ExecutablePath -ieq $settings.bridge
        }
    )
    if ($currentTask.State -eq 'Running' -or $activeProcesses.Count -gt 0) {
        throw 'The existing supervisor or Bridge is active, but its status pipe did not respond.'
    }
    $previous = [pscustomobject]@{ running = $false }
}
$oldProcess = if ($previous.running) { Get-Process -Id $previous.pid -ErrorAction SilentlyContinue }
if ($oldProcess -and $oldProcess.Path -ine $settings.bridge) { throw 'Unexpected Bridge process.' }
$backup = Join-Path $base ('rollback-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $backup
Copy-Item -LiteralPath @($catalog, $settingsPath, $launcher, $hostPath) -Destination $backup
$releaseBackup = Join-Path $backup 'plugin-release'
$failedRelease = Join-Path $backup 'failed-plugin-release'
$newReleaseMoved = $false
Stop-ScheduledTask -TaskName $taskName -TaskPath '\'
try {
    if ($oldProcess -and -not $oldProcess.WaitForExit(8000)) { throw 'The previous Bridge did not exit.' }
    if (Test-Path -LiteralPath $release) {
        $existingRelease = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $release 'plugin.json') | ConvertFrom-Json
        if ($existingRelease.name -cne 'toolin' -or $existingRelease.version -cne $version) {
            throw 'The existing plugin release directory is unexpected.'
        }
        Move-Item -LiteralPath $release -Destination $releaseBackup
    }
    $null = New-Item -ItemType Directory -Path (Split-Path -Parent $release) -Force
    Move-Item -LiteralPath $stagedRoot -Destination $release
    $newReleaseMoved = $true
    Copy-Item -LiteralPath $newCatalog -Destination $catalog -Force
    if (-not $marketWasConfigured) {
        $null = & codex plugin marketplace add $market --json | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0) { throw 'Could not register the local Toolin marketplace.' }
    }
    $receipt = (& codex plugin add toolin@toolin-local --json) | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $receipt.version -cne $version) { throw 'Codex did not install the expected release.' }
    $install = Join-Path $receipt.installedPath 'launcher/Global-Toolin.ps1'
    & powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File $install -Mode Install -Workspace $settings.workspace -Bind $settings.bind -Port $settings.port
    if ($LASTEXITCODE -ne 0) { throw 'Could not start the new global Bridge.' }
    Write-Output "Toolin $version is installed. Use the existing pairing command to pair the updated phone app."
} catch {
    $installError = $_
    Stop-ScheduledTask -TaskName $taskName -TaskPath '\' -ErrorAction SilentlyContinue
    try {
        Copy-Item -LiteralPath (Join-Path $backup 'marketplace.json') -Destination $catalog -Force
        if ($marketWasConfigured) {
            $previousVersion = [regex]::Match($currentCatalog.plugins[0].source.path, '^\./releases/(?<version>\d+\.\d+\.\d+)/toolin$').Groups['version'].Value
            $installed = (& codex plugin list --marketplace toolin-local --json) | ConvertFrom-Json
            if ($LASTEXITCODE -ne 0 -or -not ($installed.installed | Where-Object { $_.name -ceq 'toolin' -and $_.version -ceq $previousVersion -and $_.enabled })) {
                $restored = (& codex plugin add toolin@toolin-local --json) | ConvertFrom-Json
                if ($LASTEXITCODE -ne 0 -or $restored.version -cne $previousVersion) {
                    Write-Warning 'Codex plugin registration needs manual repair; restoring the supervisor configuration.'
                }
            }
        } else {
            & codex plugin remove toolin@toolin-local --json *> $null
            & codex plugin marketplace remove toolin-local --json *> $null
        }
        if ($newReleaseMoved -and (Test-Path -LiteralPath $release)) { Move-Item -LiteralPath $release -Destination $failedRelease }
        if (Test-Path -LiteralPath $releaseBackup) { Move-Item -LiteralPath $releaseBackup -Destination $release }
    } finally {
        Copy-Item -LiteralPath @((Join-Path $backup 'settings.json'), (Join-Path $backup 'Global-Toolin.ps1'), (Join-Path $backup 'toolin-supervisor-host.exe')) -Destination $globalDir -Force
        Start-ScheduledTask -TaskName $taskName -TaskPath '\'
    }
    throw $installError
}
