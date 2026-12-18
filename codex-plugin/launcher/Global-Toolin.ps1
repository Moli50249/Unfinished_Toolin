#Requires -Version 5.1
param(
    [ValidateSet('Install', 'Watch', 'Status', 'Pair', 'Remove')]
    [string] $Mode = 'Status',
    [string] $Workspace,
    [string] $Bind = '127.0.0.1',
    [ValidateRange(1, 65535)] [int] $Port = 18945,
    [int] $HostProcessId
)

$ErrorActionPreference = 'Stop'
$taskName = 'Toolin Codex Global'
$homeDir = Join-Path $env:LOCALAPPDATA 'Toolin/global'
$configPath = Join-Path $homeDir 'settings.json'
$hostPath = Join-Path $homeDir 'Global-Toolin.ps1'
$backgroundHost = Join-Path $homeDir 'toolin-supervisor-host.exe'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$sessionId = [Diagnostics.Process]::GetCurrentProcess().SessionId
$legacyShell = Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe'
$legacyArgs = "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy RemoteSigned -File `"$hostPath`" -Mode Watch"

function Get-Settings {
    if (Test-Path -LiteralPath $configPath -PathType Leaf) {
        Get-Content -Raw -Encoding UTF8 -LiteralPath $configPath | ConvertFrom-Json
    }
}

function Get-OwnedTask {
    $task = Get-ScheduledTask -TaskName $taskName -TaskPath '\' -ErrorAction SilentlyContinue
    if ($task) {
        $action = $task.Actions[0]
        $legacy = $action.Execute -ieq $legacyShell -and $action.Arguments -ceq $legacyArgs
        $current = $action.Execute -ieq $backgroundHost -and -not $action.Arguments
        if ($task.Actions.Count -ne 1 -or (-not $legacy -and -not $current)) { throw 'The task name is already used by another action.' }
    }
    $task
}

function Get-CodexDesktop {
    foreach ($candidate in Get-Process -Name ChatGPT -ErrorAction SilentlyContinue) {
        try {
            if ($candidate.SessionId -eq $sessionId -and
                $candidate.Path -match '\\WindowsApps\\OpenAI\.Codex_[^\\]+\\app\\ChatGPT\.exe$') { return $candidate.Path }
        } catch { continue }
    }
}

function Test-PluginEnabled([string] $Path) {
    try {
        $inside = $false
        foreach ($line in [IO.File]::ReadLines($Path)) {
            $text = $line.Trim()
            if ($text.StartsWith('[')) {
                if ($inside) { return $false }
                $inside = $text -ceq '[plugins."toolin@toolin-local"]'
            } elseif ($inside -and $text -match '^enabled\s*=\s*(true|false)\s*(?:#.*)?$') {
                return $Matches[1] -ceq 'true'
            }
        }
    } catch [IO.IOException] { return $false }
    return $false
}

function New-ControlPipe([string] $Name) {
    $security = [IO.Pipes.PipeSecurity]::new()
    $security.SetAccessRuleProtection($true, $false)
    $security.SetOwner($identity.User)
    $network = [Security.Principal.SecurityIdentifier]::new('S-1-5-2')
    $security.AddAccessRule([IO.Pipes.PipeAccessRule]::new($network, 'FullControl', 'Deny'))
    $security.AddAccessRule([IO.Pipes.PipeAccessRule]::new($identity.User, 'FullControl', 'Allow'))
    [IO.Pipes.NamedPipeServerStream]::new($Name, 'InOut', 1, 'Byte', 'Asynchronous', 4096, 4096, $security)
}

function Start-Bridge($Settings, [string] $DesktopExe) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $Settings.bridge
    $start.Arguments = 'serve-managed --workspace "{0}" --bind {1} --port {2}' -f $Settings.workspace, $Settings.bind, $Settings.port
    $codex = Join-Path (Split-Path -Parent $DesktopExe) 'resources/codex.exe'
    if (Test-Path -LiteralPath $codex -PathType Leaf) { $start.Arguments += ' --codex-exe "{0}"' -f $codex }
    $start.WorkingDirectory = Split-Path -Parent $Settings.bridge
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    # The remote model connection uses the operator's current local HTTP proxy.
    # Bridge's inbound listener itself does not use the proxy.
    try {
        $api = [uri]'https://api.openai.com/v1/models'
        $proxy = [Net.WebRequest]::DefaultWebProxy.GetProxy($api)
        if ($proxy -ne $api -and $proxy.Scheme -eq 'http' -and $proxy.IsLoopback -and -not $proxy.UserInfo) {
            $start.EnvironmentVariables['HTTPS_PROXY'] = $proxy.AbsoluteUri
            $start.EnvironmentVariables['HTTP_PROXY'] = $proxy.AbsoluteUri
            $start.EnvironmentVariables['NO_PROXY'] = 'localhost,127.0.0.1,::1'
        }
    } catch { }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.StandardInput.WriteLine('status')
        $process.StandardInput.Flush()
        $line = $process.StandardOutput.ReadLineAsync()
        if (-not $line.Wait(5000)) { throw 'Bridge status timeout.' }
        $result = $line.Result | ConvertFrom-Json
        if (-not $result.ok) { throw 'Bridge did not start.' }
        [pscustomobject]@{ Process = $process; Address = $result.address }
    } catch {
        Stop-Bridge $process
        throw
    }
}

function Stop-Bridge($Process) {
    if ($null -eq $Process) { return }
    try {
        if (-not $Process.HasExited) {
            $Process.StandardInput.Close()
            if (-not $Process.WaitForExit(2500)) { $Process.Kill(); $null = $Process.WaitForExit(2500) }
        }
    } catch [InvalidOperationException] {
        # The child may have exited while closing its control stream.
    } finally { $Process.Dispose() }
}

if ($Mode -eq 'Install') {
    $old = Get-Settings
    $task = Get-OwnedTask
    if (-not $Workspace -and $old) { $Workspace = $old.workspace }
    if (-not $Workspace) { throw 'Pass the exact project directory with -Workspace.' }
    $folder = Get-Item -LiteralPath $Workspace
    if (-not $folder.PSIsContainer -or $null -eq $folder.Parent) { throw 'Choose a project directory, not a drive root.' }
    if ($folder.FullName -match '["\r\n]') { throw 'Invalid project path.' }
    $address = [Net.IPAddress]::Parse($Bind)
    if ($address.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork) { throw 'Choose an explicit IPv4 address.' }
    $a, $b, $rest = $address.GetAddressBytes()
    $allowed = $a -eq 127 -or $a -eq 10 -or ($a -eq 172 -and $b -ge 16 -and $b -le 31) -or
        ($a -eq 192 -and $b -eq 168) -or ($a -eq 169 -and $b -eq 254) -or ($a -eq 100 -and $b -ge 64 -and $b -le 127)
    if (-not $allowed) { throw 'Choose a loopback, LAN, or Tailscale address.' }
    $bin = Join-Path (Split-Path -Parent $PSScriptRoot) 'bin'
    $bridge = Join-Path $bin 'toolin-bridge.exe'
    $hostSource = Join-Path $bin 'toolin-supervisor-host.exe'
    if ($PSCommandPath -ieq $hostPath -and $old) { $bridge = $old.bridge; $hostSource = $backgroundHost }
    if (-not (Test-Path -LiteralPath $bridge -PathType Leaf) -or -not (Test-Path -LiteralPath $hostSource -PathType Leaf)) {
        throw 'The installed Toolin bridge or console-free host was not found.'
    }
    $version = & $bridge --version
    $manifestPath = Join-Path (Split-Path -Parent $PSScriptRoot) 'plugin.json'
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
        $pluginRoot = Split-Path -Parent (Split-Path -Parent $bridge)
        $manifestPath = Join-Path $pluginRoot 'plugin.json'
    }
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) { throw 'Toolin plugin manifest was not found.' }
    $manifest = Get-Content -Raw -Encoding UTF8 -LiteralPath $manifestPath | ConvertFrom-Json
    $expectedVersion = "toolin-bridge $($manifest.version) protocol 1"
    if ($LASTEXITCODE -ne 0 -or $version -cne $expectedVersion) { throw 'Incompatible Toolin bridge version.' }
    if ($task) { Stop-ScheduledTask -TaskName $taskName -TaskPath '\' -ErrorAction SilentlyContinue }
    $null = New-Item -ItemType Directory -Path $homeDir -Force
    if ($PSCommandPath -ine $hostPath) { Copy-Item -LiteralPath $PSCommandPath -Destination $hostPath -Force }
    if ($hostSource -ine $backgroundHost) { Copy-Item -LiteralPath $hostSource -Destination $backgroundHost -Force }
    $codexHome = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $HOME '.codex' }
    $settings = [ordered]@{
        workspace = $folder.FullName.TrimEnd('\', '/'); bind = $address.ToString(); port = $Port; bridge = $bridge
        control = [guid]::NewGuid().ToString('N'); codexConfig = (Join-Path $codexHome 'config.toml')
    }
    [IO.File]::WriteAllText($configPath, ($settings | ConvertTo-Json -Compress), [Text.UTF8Encoding]::new($false))
    $action = New-ScheduledTaskAction -Execute $backgroundHost
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $identity.Name
    $principal = New-ScheduledTaskPrincipal -UserId $identity.Name -LogonType Interactive -RunLevel Limited
    $schedule = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew
    $null = Register-ScheduledTask -TaskName $taskName -TaskPath '\' -Action $action -Trigger $trigger -Principal $principal -Settings $schedule -Force
    Start-ScheduledTask -TaskName $taskName -TaskPath '\'
    Write-Output 'Toolin global supervisor registered for the current Windows user.'
    return
}

if ($Mode -eq 'Remove') {
    if (Get-OwnedTask) {
        Stop-ScheduledTask -TaskName $taskName -TaskPath '\' -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $taskName -TaskPath '\' -Confirm:$false
    }
    if (Test-Path -LiteralPath $configPath -PathType Leaf) { Remove-Item -LiteralPath $configPath }
    Write-Output 'Toolin global supervisor removed. The Codex plugin remains installed.'
    return
}

$settings = Get-Settings
if (-not $settings -or $settings.control -notmatch '^[a-f0-9]{32}$') { throw 'Toolin global mode is not configured.' }
$pipeName = "toolin-$sessionId-$($settings.control)"
$utf8 = [Text.UTF8Encoding]::new($false)

if ($Mode -ne 'Watch') {
    if ($Mode -eq 'Pair' -and [Console]::IsOutputRedirected) { throw 'Open pairing in a local interactive PowerShell window.' }
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $pipeName, 'InOut')
    try {
        $pipe.Connect(5000)
        $writer = [IO.StreamWriter]::new($pipe, $utf8)
        $reader = [IO.StreamReader]::new($pipe, $utf8)
        $writer.WriteLine($Mode.ToLowerInvariant())
        $writer.Flush()
        $response = $reader.ReadLineAsync()
        if (-not $response.Wait(6000)) { throw 'Toolin global supervisor did not respond.' }
        $reply = $response.Result | ConvertFrom-Json
        if (-not $reply.ok) { throw $reply.error }
        if ($Mode -eq 'Pair') { $reply.code | ConvertTo-Json -Depth 5 -Compress }
        else { $reply | ConvertTo-Json -Compress }
    } finally { $pipe.Dispose() }
    return
}

$child = $null
$server = $null
$accept = $null
$failures = 0
$nextStart = [DateTime]::MinValue
$owner = Get-Process -Id $HostProcessId -ErrorAction SilentlyContinue
if (-not $owner -or $owner.Path -ine $backgroundHost) { throw 'Start Watch with the installed Toolin supervisor host.' }
$null = $owner.Handle
try {
    while (-not $owner.HasExited -and (Test-Path -LiteralPath $configPath -PathType Leaf)) {
        $desktopExe = Get-CodexDesktop
        $desktop = [bool]$desktopExe
        $enabled = Test-PluginEnabled $settings.codexConfig
        $eligible = $desktop -and $enabled -and (Test-Path -LiteralPath $settings.bridge -PathType Leaf)
        if (-not $eligible -and $child) {
            Stop-Bridge $child.Process
            $child = $null
        }
        if (-not $eligible) { $failures = 0; $nextStart = [DateTime]::MinValue }
        if ($child -and $child.Process.HasExited) {
            Stop-Bridge $child.Process
            $child = $null
            $failures++
            $nextStart = [DateTime]::UtcNow.AddSeconds(5)
        }
        if ($eligible -and -not $child -and $failures -lt 3 -and [DateTime]::UtcNow -ge $nextStart) {
            try { $child = Start-Bridge $settings $desktopExe } catch { $failures++; $nextStart = [DateTime]::UtcNow.AddSeconds(5) }
        }

        if (-not $server) { $server = New-ControlPipe $pipeName; $accept = $server.WaitForConnectionAsync() }
        if (-not $accept.Wait(750)) { continue }
        try {
            $reader = [IO.StreamReader]::new($server, $utf8)
            $writer = [IO.StreamWriter]::new($server, $utf8)
            $read = $reader.ReadLineAsync()
            if (-not $read.Wait(1000)) { continue }
            $reply = @{ ok = $false; error = 'Bridge is not running or has no private network address.' }
            if ($read.Result -ceq 'status') {
                $reply = @{ ok = $true; desktop = $desktop; enabled = $enabled; running = ($null -ne $child); failures = $failures; workspace = $settings.workspace }
                if ($child) { $reply.address = $child.Address; $reply.pid = $child.Process.Id }
            } elseif ($read.Result -ceq 'pair' -and $child -and -not [Net.IPAddress]::IsLoopback([Net.IPAddress]::Parse($settings.bind))) {
                $child.Process.StandardInput.WriteLine('pair')
                $child.Process.StandardInput.Flush()
                $line = $child.Process.StandardOutput.ReadLineAsync()
                if ($line.Wait(2500)) { $reply = $line.Result | ConvertFrom-Json }
                else { Stop-Bridge $child.Process; $child = $null; $failures++; $nextStart = [DateTime]::UtcNow.AddSeconds(5) }
            }
            $writer.WriteLine(($reply | ConvertTo-Json -Depth 5 -Compress))
            $writer.Flush()
        } catch {
            # A disconnected local client never affects the desktop.
        } finally { $server.Dispose(); $server = $null }
    }
} finally {
    if ($server) { $server.Dispose() }
    if ($child) { Stop-Bridge $child.Process }
    $owner.Dispose()
}
