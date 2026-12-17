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

function Test-LocalPort([int]$port) {
    $tcp = $null
    $iar = $null
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $iar = $tcp.BeginConnect("127.0.0.1", $port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(200)) {
            $tcp.EndConnect($iar)
            return $true
        }
    } catch {
    } finally {
        if ($null -ne $iar -and $null -ne $iar.AsyncWaitHandle) { try { $iar.AsyncWaitHandle.Close() } catch {} }
        if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
    }
    return $false
}

function Get-GitBlobShaLocal([string]$filePath) {
    $sha1 = $null
    $fs = $null
    try {
        if (-not (Test-Path -LiteralPath $filePath -PathType Leaf)) { return "" }
        $fi = New-Object System.IO.FileInfo($filePath)
        $sha1 = [System.Security.Cryptography.SHA1]::Create()
        $hdr = [System.Text.Encoding]::ASCII.GetBytes("blob " + $fi.Length + "`0")
        [void]$sha1.TransformBlock($hdr, 0, $hdr.Length, $hdr, 0)
        $buf = New-Object byte[] 1048576
        $fs = [System.IO.File]::OpenRead($filePath)
        while ($true) {
            $read = $fs.Read($buf, 0, $buf.Length)
            if ($read -le 0) { break }
            [void]$sha1.TransformBlock($buf, 0, $read, $buf, 0)
        }
        [void]$sha1.TransformFinalBlock($buf, 0, 0)
        return (($sha1.Hash | ForEach-Object { $_.ToString("x2") }) -join "")
    } catch {
        return ""
    } finally {
        if ($fs) { try { $fs.Dispose() } catch {} }
        if ($sha1) { try { $sha1.Dispose() } catch {} }
    }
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
$happFilter = "Name='xray.exe' OR Name='sing-box.exe' OR Name='tun2proxy-bin.exe'"
$waitEnd = (Get-Date).AddSeconds(5)
while ((Get-Date) -lt $waitEnd) {
    $lingering = Get-CimInstance Win32_Process -Filter $happFilter -ErrorAction SilentlyContinue | Where-Object { $happPaths -contains $_.ExecutablePath }
    if (-not $lingering) { break }
    Start-Sleep -Milliseconds 300
}
Get-CimInstance Win32_Process -Filter $happFilter -ErrorAction SilentlyContinue | Where-Object { $happPaths -contains $_.ExecutablePath } | ForEach-Object {
    Write-InstallLog "Force-stopping lingering Happ child PID=$($_.ProcessId) ($($_.ExecutablePath))"
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
}

# 2. Harden installation folder & ensure auth.token, ui-settings.json, state.json ACLs (universal SIDs)
function Invoke-IcaclsChecked([string]$targetPath, [string[]]$icaclsArgs) {
    & icacls.exe $targetPath @icaclsArgs | Out-Null
    if ($LASTEXITCODE -ne 0) {
        Write-InstallLog "WARNING: icacls.exe failed (exit=$LASTEXITCODE) on $targetPath"
    }
}

Invoke-IcaclsChecked $base @("/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)(F)", "/grant:r", "*S-1-5-32-544:(OI)(CI)(F)", "/grant:r", "*S-1-5-32-545:(OI)(CI)(RX)")
foreach ($subDir in @("$base\bin", "$base\lib", "$base\logs", "$base\src")) {
    if (Test-Path -LiteralPath $subDir) {
        Invoke-IcaclsChecked $subDir @("/reset", "/T", "/C")
    }
}
foreach ($sysFile in @("$base\UnityMeshService.exe", "$base\run-vpn.ps1", "$base\install-admin.ps1", "$base\uninstall-admin.ps1", "$base\install-admin.cmd", "$base\Uninstall-UnityMeshVPN.cmd")) {
    if (Test-Path -LiteralPath $sysFile) {
        Invoke-IcaclsChecked $sysFile @("/reset", "/C")
    }
}
foreach ($staleFile in @("$base\xray.json", "$base\xray-ai.runtime.json", "$base\logs\xray-ai.log", "$base\logs\xray-ai.err.log")) {
    if (Test-Path -LiteralPath $staleFile) {
        try { [System.IO.File]::Delete($staleFile) } catch { Remove-Item -LiteralPath $staleFile -Force -ErrorAction SilentlyContinue }
    }
}
foreach ($secFile in @("$base\xray-direct.json", "$base\xray.runtime.json", "$base\xray.rules.json", "$base\sing-box.json", "$base\sing-box.runtime.json", "$base\subscriptions.json", "$base\hy2-relay.json")) {
    if (Test-Path -LiteralPath $secFile) {
        Invoke-IcaclsChecked $secFile @("/inheritance:r", "/grant:r", "*S-1-5-18:(F)", "/grant:r", "*S-1-5-32-544:(F)")
    }
}
if (Test-Path -LiteralPath "$base\probe") {
    Invoke-IcaclsChecked "$base\probe" @("/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)(F)", "/grant:r", "*S-1-5-32-544:(OI)(CI)(F)")
}

try {
    $cfgShas = @{}
    foreach ($pair in @(
        @{ RepoPath = "payload/xray-direct.json"; LocalPath = "$base\xray-direct.json" },
        @{ RepoPath = "payload/sing-box.json";    LocalPath = "$base\sing-box.json" }
    )) {
        $sVal = Get-GitBlobShaLocal $pair.LocalPath
        if (-not [string]::IsNullOrWhiteSpace($sVal)) { $cfgShas[$pair.RepoPath] = $sVal }
    }
    $cfgShasPath = "$base\config-shas.json"
    [System.IO.File]::WriteAllText($cfgShasPath, ($cfgShas | ConvertTo-Json -Compress), $utf8NoBom)
    Invoke-IcaclsChecked $cfgShasPath @("/inheritance:r", "/grant:r", "*S-1-5-18:(F)", "/grant:r", "*S-1-5-32-544:(F)", "/grant:r", "*S-1-5-32-545:(R)")
} catch {
    Write-InstallLog "WARNING: Failed writing config-shas.json: $_"
}

$tokenPath = "$base\auth.token"
$rawTok = if (Test-Path -LiteralPath $tokenPath) { [string](Get-Content -LiteralPath $tokenPath -Raw -ErrorAction SilentlyContinue) } else { "" }
$existingTok = $rawTok.Trim()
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
Invoke-IcaclsChecked $tokenPath @("/inheritance:r", "/grant:r", "*S-1-5-18:(F)", "/grant:r", "*S-1-5-32-544:(F)", "/grant:r", "*S-1-5-32-545:(R)")
Write-InstallLog "Applied hardened ACLs to install folder, configs, and auth.token."

$uiSettingsPath = "$base\ui-settings.json"
if (-not (Test-Path -LiteralPath $uiSettingsPath)) {
    [System.IO.File]::WriteAllText($uiSettingsPath, "{}", $utf8NoBom)
}
$statePath = "$base\state.json"
if (-not (Test-Path -LiteralPath $statePath)) {
    [System.IO.File]::WriteAllText($statePath, '{"autostart_vpn":true,"discord_tun_enabled":true}', $utf8NoBom)
    Write-InstallLog "Created default state.json."
}
foreach ($userWritable in @($statePath, $uiSettingsPath, "$base\UnityMeshVPN.exe", "$base\update-from-github.ps1", "$base\version.txt", "$base\app.ico")) {
    if (Test-Path -LiteralPath $userWritable) {
        Invoke-IcaclsChecked $userWritable @("/inheritance:r", "/grant:r", "*S-1-5-18:(F)", "/grant:r", "*S-1-5-32-544:(F)", "/grant:r", "*S-1-5-32-545:(M)")
    }
}

$stateObj = @{ autostart_vpn = $true; discord_tun_enabled = $true }
try {
    $parsed = (Get-Content $statePath -Raw -Encoding UTF8) | ConvertFrom-Json
    if ($null -ne $parsed.autostart_vpn) { $stateObj.autostart_vpn = [bool]$parsed.autostart_vpn }
    if ($null -ne $parsed.discord_tun_enabled) { $stateObj.discord_tun_enabled = [bool]$parsed.discord_tun_enabled }
} catch {}

# 3. Stop legacy task / existing service & stale binaries, then register and start native Windows Service
$taskName = "UnityMeshVPN"
$svcName  = "UnityMeshVPN"
$svcExe   = "$base\UnityMeshService.exe"

$oldTask = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
if ($oldTask) {
    Write-InstallLog "Removing legacy Scheduled Task '$taskName'..."
    Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
}

$curSvc = Get-Service -Name $svcName -ErrorAction SilentlyContinue
if ($curSvc -and $curSvc.Status -ne 'Stopped') {
    Write-InstallLog "Stopping existing Windows Service '$svcName'..."
    Stop-Service -Name $svcName -Force -ErrorAction SilentlyContinue
    try { $curSvc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(8)) } catch {}
}

Get-CimInstance Win32_Process -Filter "Name='UnityMeshService.exe' OR Name='xray.exe' OR Name='sing-box.exe' OR Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -eq $svcExe -or
    $_.ExecutablePath -eq "$base\bin\xray.exe" -or
    $_.ExecutablePath -eq "$base\bin\sing-box.exe" -or
    ($_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\(run-vpn|logs\\geodata-worker)\.ps1'))
} | ForEach-Object {
    Write-InstallLog "Stopping stale $($_.Name) PID=$($_.ProcessId)"
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
}
Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" } | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue

$psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
$daemonArgs = "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$base\run-vpn.ps1`""
$usedWinService = $false

if (Test-Path -LiteralPath $svcExe -PathType Leaf) {
    $existingSvc = Get-Service -Name $svcName -ErrorAction SilentlyContinue
    $svcBinPath = '\"' + $svcExe + '\"'
    if ($existingSvc) {
        & sc.exe config $svcName binPath= $svcBinPath start= auto obj= LocalSystem DisplayName= "UnityMesh VPN Service" | Out-Null
    } else {
        & sc.exe create $svcName binPath= $svcBinPath start= auto obj= LocalSystem DisplayName= "UnityMesh VPN Service" | Out-Null
    }
    if ($LASTEXITCODE -eq 0) {
        & sc.exe description $svcName "UnityMesh VPN background controller (auto-starts reliably on boot regardless of Windows Energy Saver)" | Out-Null
        & sc.exe failure $svcName reset= 86400 actions= restart/3000/restart/5000/restart/10000 | Out-Null
        Write-InstallLog "Registered Windows Service '$svcName' (LocalSystem, Automatic)."
        try {
            Start-Service -Name $svcName -ErrorAction Stop
            $usedWinService = $true
            Write-InstallLog "Started Windows Service '$svcName'."
        } catch {
            & sc.exe start $svcName | Out-Null
            if ($LASTEXITCODE -eq 0) {
                $usedWinService = $true
                Write-InstallLog "Started Windows Service '$svcName' via sc.exe."
            } else {
                Write-InstallLog "WARNING: Failed to start Windows Service '$svcName': $_"
            }
        }
    } else {
        Write-InstallLog "WARNING: sc.exe failed registering '$svcName' (exit=$LASTEXITCODE); falling back to Scheduled Task."
    }
}

if (-not $usedWinService) {
    $action = New-ScheduledTaskAction -Execute $psExe -Argument $daemonArgs
    $trigger = New-ScheduledTaskTrigger -AtStartup
    $principal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -MultipleInstances IgnoreNew -Priority 4
    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    Write-InstallLog "Registered fallback Scheduled Task '$taskName' (SYSTEM, AtStartup)."
    Start-ScheduledTask -TaskName $taskName
}

# Register Windows Apps & Features uninstaller entry
try {
    $uninstKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\UnityMeshVPN"
    $rawVer = if (Test-Path -LiteralPath "$base\version.txt") { [string](Get-Content -LiteralPath "$base\version.txt" -Raw -ErrorAction SilentlyContinue) } else { "" }
    $verStr = $rawVer.Trim()
    if ([string]::IsNullOrWhiteSpace($verStr)) { $verStr = "3.20.1" }
    $uninstCmd = "`"$base\UnityMeshVPN.exe`" --uninstall"
    if (-not (Test-Path -LiteralPath "$base\UnityMeshVPN.exe") -and (Test-Path -LiteralPath "$base\Uninstall-UnityMeshVPN.cmd")) {
        $uninstCmd = "cmd.exe /c `"$base\Uninstall-UnityMeshVPN.cmd`""
    }
    if (-not (Test-Path -LiteralPath $uninstKey)) { New-Item -Path $uninstKey -Force | Out-Null }
    Set-ItemProperty -Path $uninstKey -Name "DisplayName" -Value "UnityMesh VPN" -Type String
    Set-ItemProperty -Path $uninstKey -Name "Publisher" -Value "UnityMesh" -Type String
    Set-ItemProperty -Path $uninstKey -Name "DisplayVersion" -Value $verStr -Type String
    if (Test-Path -LiteralPath "$base\app.ico") {
        Set-ItemProperty -Path $uninstKey -Name "DisplayIcon" -Value "$base\app.ico" -Type String
    }
    Set-ItemProperty -Path $uninstKey -Name "InstallLocation" -Value $base -Type String
    Set-ItemProperty -Path $uninstKey -Name "UninstallString" -Value $uninstCmd -Type String
    Set-ItemProperty -Path $uninstKey -Name "NoModify" -Value 1 -Type DWord
    Set-ItemProperty -Path $uninstKey -Name "NoRepair" -Value 1 -Type DWord
} catch {
    Write-InstallLog "WARNING: Failed registering Uninstall entry: $_"
}

Write-InstallLog "Checking if daemon spawned (up to 6s)..."

$daemonSpawned = $false
$spawnDeadline = (Get-Date).AddSeconds(6)
while ((Get-Date) -lt $spawnDeadline) {
    $dProc = Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\run-vpn\.ps1')
    } | Select-Object -First 1
    if ($dProc -or (Test-LocalPort 10810)) {
        $daemonSpawned = $true
        break
    }
    Start-Sleep -Milliseconds 300
}

if (-not $daemonSpawned) {
    $svcCur = Get-Service -Name $svcName -ErrorAction SilentlyContinue
    if ($svcCur -and ($svcCur.Status -in @('Running', 'StartPending'))) {
        Write-InstallLog "Windows Service '$svcName' is $($svcCur.Status); waiting up to 15s for 127.0.0.1:10810 instead of spawning duplicate WMI daemon..."
        $svcWaitDeadline = (Get-Date).AddSeconds(15)
        while ((Get-Date) -lt $svcWaitDeadline) {
            if (Test-LocalPort 10810) {
                $daemonSpawned = $true
                break
            }
            Start-Sleep -Milliseconds 300
        }
    } else {
        $tState = ""
        $tRes = ""
        try {
            $tCur = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
            if ($tCur) { $tState = [string]$tCur.State }
            $tInf = Get-ScheduledTaskInfo -TaskName $taskName -ErrorAction SilentlyContinue
            if ($tInf) { $tRes = [string]$tInf.LastTaskResult }
        } catch {}
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
        Write-InstallLog "Task Scheduler deferred/blocked start (state=$tState, lastResult=$tRes, e.g. Windows Energy Saver); launching elevated daemon directly..."
        try {
            $launchedDetached = $false
            try {
                $startup = ([wmiclass]"Win32_ProcessStartup").CreateInstance()
                $startup.ShowWindow = [uint16]0
                $wmiRes = ([wmiclass]"Win32_Process").Create(("`"$psExe`" $daemonArgs"), $base, $startup)
                if ($wmiRes -and $wmiRes.ReturnValue -eq 0) {
                    $launchedDetached = $true
                    Write-InstallLog "Launched detached elevated daemon via WMI (PID=$($wmiRes.ProcessId))."
                }
            } catch {}
            if (-not $launchedDetached) {
                Start-Process -FilePath $psExe -ArgumentList $daemonArgs -WorkingDirectory $base -WindowStyle Hidden | Out-Null
            }
        } catch {
            Write-InstallLog "ERROR launching elevated daemon directly: $_"
        }
    }
}

Write-InstallLog "Waiting up to 45s for 127.0.0.1:10810 and VPN readiness..."

function Get-DaemonLiveStatus([string]$tok) {
    $resp = $null
    $sr = $null
    try {
        if ([string]::IsNullOrWhiteSpace($tok)) { return $null }
        $req = [System.Net.HttpWebRequest]::Create("http://127.0.0.1:10810/status")
        $req.Method = "GET"
        $req.Proxy = $null
        $req.Timeout = 1500
        $req.ReadWriteTimeout = 1500
        $req.Headers["x-unitymesh-token"] = $tok
        $resp = $req.GetResponse()
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream(), [System.Text.Encoding]::UTF8)
        $json = $sr.ReadToEnd()
        if (-not [string]::IsNullOrWhiteSpace($json)) {
            return ($json | ConvertFrom-Json)
        }
    } catch {
        try {
            $ex = $_.Exception
            if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
            elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
        } catch {}
    } finally {
        if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
        if ($null -ne $resp) { try { $resp.Close() } catch {} }
    }
    return $null
}

$ready = $false
$socksOk = $false
$apiOk = $false
$tunOk = $true
$rawTokVal = if (Test-Path -LiteralPath $tokenPath) { [string](Get-Content -LiteralPath $tokenPath -Raw -ErrorAction SilentlyContinue) } else { "" }
$tokVal = $rawTokVal.Trim()
$deadline = (Get-Date).AddSeconds(45)
while ((Get-Date) -lt $deadline) {
    $apiOk   = Test-LocalPort 10810
    $tunOk   = $true
    $liveSt  = if ($apiOk) { Get-DaemonLiveStatus $tokVal } else { $null }
    if ($null -ne $liveSt) {
        $isStarting = [bool]$liveSt.starting
        $socksOk = [bool]$liveSt.socks_listening
        $needTun = [bool]$liveSt.vpn_enabled -and ([bool]$liveSt.full_vpn -or [bool]$liveSt.discord_tun_enabled -or [bool]$liveSt.singbox_running)
        if ($needTun) {
            $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
            $dns   = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
            $dnsEmpty = ($null -eq $dns) -or ($null -eq $dns.ServerAddresses) -or ($dns.ServerAddresses.Count -eq 0)
            if ([bool]$liveSt.full_vpn) {
                $tunOk = ($null -ne $iface) -and ($iface.InterfaceMetric -eq 5) -and ($dns -and $dns.ServerAddresses -contains '172.20.0.2')
            } else {
                $tunOk = ($null -ne $iface) -and ($iface.InterfaceMetric -eq 500) -and $dnsEmpty
            }
        } else {
            $tunOk = $true
        }
        $needSocks = [bool]$liveSt.vpn_enabled
        if ((-not $isStarting) -and (-not $needSocks -or $socksOk) -and $apiOk -and $tunOk) {
            $ready = $true
            break
        }
    }
    Start-Sleep -Milliseconds 400
}

ipconfig /flushdns | Out-Null
Write-InstallLog "Flushed Windows DNS cache."

if ($ready) {
    Write-InstallLog "SUCCESS: 127.0.0.1:10810 & VPN ready (socks=$socksOk, autostart_vpn=$($stateObj.autostart_vpn), discord_tun=$($stateObj.discord_tun_enabled))."
    exit 0
} else {
    Write-InstallLog "WARNING: Readiness check did not fully match within 45s (socks=$socksOk, api=$apiOk, tun=$tunOk)."
    exit 2
}
