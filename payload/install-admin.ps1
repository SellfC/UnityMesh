$ErrorActionPreference = 'Continue'
$base = "C:\Users\Public\Documents\UnityMeshVPN"
$logDir = "$base\logs"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$installLog = "$logDir\install.log"
"" | Set-Content -Path $installLog -Encoding UTF8
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Write-InstallLog([string]$msg) {
    $line = "[{0}] {1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $msg
    Write-Output $line
    Add-Content -Path $installLog -Value $line -Encoding UTF8
}

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-InstallLog "ERROR: install-admin.ps1 must run as Administrator."
    exit 1
}

Write-InstallLog "=== Starting UnityMeshVPN Elevated Install ==="

# 1. Gracefully stop Happ UI and HappService so WFP DNS filters & happ-xray cleanly unload
Get-Process -Name "Happ" -ErrorAction SilentlyContinue | ForEach-Object {
    Write-InstallLog "Stopping Happ.exe PID=$($_.Id)"
    Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
}

$happSvc = Get-Service -Name "HappService" -ErrorAction SilentlyContinue
if ($happSvc) {
    if ($happSvc.Status -ne 'Stopped') {
        Write-InstallLog "Stopping HappService (status=$($happSvc.Status))..."
        Stop-Service -Name "HappService" -Force -ErrorAction SilentlyContinue
        try {
            $happSvc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(10))
            Write-InstallLog "HappService stopped cleanly."
        } catch {
            Write-InstallLog "WARNING: Timed out waiting for HappService to stop."
        }
    } else {
        Write-InstallLog "HappService already stopped."
    }
    Set-Service -Name "HappService" -StartupType Manual -ErrorAction SilentlyContinue
    Write-InstallLog "Set HappService StartupType to Manual."
}

$happPaths = @(
    "C:\Program Files\FlyFrogLLC\Happ\core\xray.exe",
    "C:\Program Files\FlyFrogLLC\Happ\tun\sing-box.exe",
    "C:\Program Files\FlyFrogLLC\Happ\tun2\tun2proxy-bin.exe"
)
$waitEnd = (Get-Date).AddSeconds(5)
while ((Get-Date) -lt $waitEnd) {
    $lingering = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $happPaths -contains $_.ExecutablePath }
    if (-not $lingering) { break }
    Start-Sleep -Milliseconds 300
}
Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $happPaths -contains $_.ExecutablePath } | ForEach-Object {
    Write-InstallLog "Force-stopping lingering Happ child PID=$($_.ProcessId) ($($_.ExecutablePath))"
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
}

# 2. Ensure auth.token and state.json exist with proper ACLs (universal SIDs)
$tokenPath = "$base\auth.token"
$existingTok = if (Test-Path $tokenPath) { (Get-Content $tokenPath -Raw -ErrorAction SilentlyContinue).Trim() } else { "" }
if ([string]::IsNullOrWhiteSpace($existingTok)) {
    $rng = New-Object System.Security.Cryptography.RNGCryptoServiceProvider
    $bytes = New-Object byte[] 32
    $rng.GetBytes($bytes)
    $rng.Dispose()
    $hex = ([System.BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant()
    [System.IO.File]::WriteAllText($tokenPath, $hex, $utf8NoBom)
    Write-InstallLog "Generated new auth.token."
} else {
    Write-InstallLog "Preserved existing auth.token."
}
& icacls.exe $tokenPath /inheritance:r /grant:r "*S-1-5-18:(F)" /grant:r "*S-1-5-32-544:(F)" /grant:r "*S-1-5-32-545:(R)" | Out-Null
Write-InstallLog "Applied ACLs to auth.token."

$statePath = "$base\state.json"
if (-not (Test-Path $statePath)) {
    [System.IO.File]::WriteAllText($statePath, '{"autostart_vpn":true,"discord_tun_enabled":true}', $utf8NoBom)
    Write-InstallLog "Created default state.json."
}
& icacls.exe $statePath /grant:r "*S-1-5-18:(F)" /grant:r "*S-1-5-32-544:(F)" /grant:r "*S-1-5-32-545:(M)" | Out-Null

$stateObj = @{ autostart_vpn = $true; discord_tun_enabled = $true }
try {
    $parsed = (Get-Content $statePath -Raw -Encoding UTF8) | ConvertFrom-Json
    if ($null -ne $parsed.autostart_vpn) { $stateObj.autostart_vpn = [bool]$parsed.autostart_vpn }
    if ($null -ne $parsed.discord_tun_enabled) { $stateObj.discord_tun_enabled = [bool]$parsed.discord_tun_enabled }
} catch {}

# 3. Stop existing task & stale binaries, then register and start UnityMeshVPN task
$taskName = "UnityMeshVPN"
$oldTask = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
if ($oldTask) {
    Write-InstallLog "Stopping and replacing existing Scheduled Task '$taskName'..."
    Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
}

Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -eq "$base\bin\xray.exe" -or $_.ExecutablePath -eq "$base\bin\sing-box.exe"
} | ForEach-Object {
    Write-InstallLog "Stopping stale $($_.Name) PID=$($_.ProcessId)"
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
}
Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" } | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue

$action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$base\run-vpn.ps1`""
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew -Priority 4

Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Write-InstallLog "Registered Scheduled Task '$taskName' (SYSTEM, AtStartup)."

Start-ScheduledTask -TaskName $taskName
Write-InstallLog "Started Scheduled Task '$taskName'. Waiting up to 45s for 127.0.0.1:10808 and 127.0.0.1:10810..."

function Test-LocalPort([int]$port) {
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $iar = $tcp.BeginConnect("127.0.0.1", $port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(200)) {
            $tcp.EndConnect($iar)
            $tcp.Close()
            return $true
        }
        $tcp.Close()
    } catch {}
    return $false
}

$ready = $false
$socksOk = $false
$apiOk = $false
$tunOk = $true
$deadline = (Get-Date).AddSeconds(45)
while ((Get-Date) -lt $deadline) {
    $socksOk = Test-LocalPort 10808
    $apiOk   = Test-LocalPort 10810
    $tunOk   = $true
    if ($stateObj.autostart_vpn -and $stateObj.discord_tun_enabled) {
        $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $dns   = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $dnsEmpty = ($null -eq $dns) -or ($null -eq $dns.ServerAddresses) -or ($dns.ServerAddresses.Count -eq 0)
        $tunOk = ($null -ne $iface) -and ($iface.InterfaceMetric -eq 500) -and $dnsEmpty
    }

    if ($socksOk -and $apiOk -and $tunOk) {
        $ready = $true
        break
    }
    Start-Sleep -Milliseconds 400
}

ipconfig /flushdns | Out-Null
Write-InstallLog "Flushed Windows DNS cache."

if ($ready) {
    Write-InstallLog "SUCCESS: 127.0.0.1:10808 & 127.0.0.1:10810 listening (autostart_vpn=$($stateObj.autostart_vpn), discord_tun=$($stateObj.discord_tun_enabled))."
    exit 0
} else {
    Write-InstallLog "WARNING: Readiness check did not fully match within 45s (socks=$socksOk, api=$apiOk, tun=$tunOk)."
    exit 2
}
