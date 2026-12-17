$ErrorActionPreference = 'Continue'
$base = "C:\Users\Public\Documents\UnityMeshVPN"
$binDir = "$base\bin"
$logDir = "$base\logs"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

# Guard against duplicate daemon launches (e.g. direct elevated fallback + delayed Task Scheduler start)
try {
    $existingDaemon = Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.ProcessId -ne $PID -and $_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\run-vpn\.ps1')
    } | Select-Object -First 1
    if ($existingDaemon) {
        $apiAlive = $false
        $probeTcp = $null
        $iar = $null
        try {
            $probeTcp = New-Object System.Net.Sockets.TcpClient
            $iar = $probeTcp.BeginConnect("127.0.0.1", 10810, $null, $null)
            if ($iar.AsyncWaitHandle.WaitOne(150)) {
                $probeTcp.EndConnect($iar)
                $apiAlive = $true
            }
        } catch {}
        finally {
            if ($null -ne $iar -and $null -ne $iar.AsyncWaitHandle) { try { $iar.AsyncWaitHandle.Close() } catch {} }
            if ($null -ne $probeTcp) { try { $probeTcp.Close() } catch {} }
        }
        if ($apiAlive) { exit 0 }
    }
} catch {}

$daemonLog = "$logDir\daemon.log"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$script:logWriteCount = 0

function Rotate-LogFile([string]$path, [int64]$maxBytes, [switch]$ForceRotate) {
    try {
        if (-not (Test-Path -LiteralPath $path)) { return }
        $len = (Get-Item -LiteralPath $path -ErrorAction Stop).Length
        if (-not $ForceRotate -and $len -le $maxBytes) { return }
        if ($len -le 0) { return }
        $prev = "$path.prev"
        if ($len -gt $maxBytes) {
            $tail = Get-Content -LiteralPath $path -Tail 1500 -Encoding UTF8 -ErrorAction SilentlyContinue
            if ($tail) {
                [System.IO.File]::WriteAllLines($prev, [string[]]@($tail), $utf8NoBom)
            }
            [System.IO.File]::WriteAllText($path, "", $utf8NoBom)
        } else {
            Move-Item -LiteralPath $path -Destination $prev -Force -ErrorAction SilentlyContinue
        }
    } catch {}
}

Rotate-LogFile $daemonLog 1048576 -ForceRotate
"" | Set-Content -Path $daemonLog -Encoding UTF8

function Write-DaemonLog([string]$msg) {
    try {
        $line = "[{0}] {1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $msg
        Add-Content -Path $daemonLog -Value $line -Encoding UTF8 -ErrorAction SilentlyContinue
        $script:logWriteCount++
        if (($script:logWriteCount % 500) -eq 0) {
            Rotate-LogFile $daemonLog 1048576
        }
    } catch {}
}

$xrayExe        = "$binDir\xray.exe"
$sbExe          = "$binDir\sing-box.exe"
$xrayRuntimeCfg = "$base\xray.runtime.json"
$xrayRulesCfg   = "$base\xray.rules.json"
$xrayDirectCfg  = "$base\xray-direct.json"
$sbCfg          = "$base\sing-box.json"
$sbRuntimeCfg   = "$base\sing-box.runtime.json"
$hy2Cfg         = "$base\hy2-relay.json"
$probeDir       = "$base\probe"
$xrayAccessLog  = "$logDir\xray-access.log"
$statePath      = "$base\state.json"
$subsPath       = "$base\subscriptions.json"
$tokenPath      = "$base\auth.token"
$script:hy2Proc = $null

function Get-MonoSec {
    return ([double][System.Diagnostics.Stopwatch]::GetTimestamp()) / ([double][System.Diagnostics.Stopwatch]::Frequency)
}

function Set-AdminOnlyFileAcl([string]$filePath) {
    if ([string]::IsNullOrWhiteSpace($filePath) -or (-not (Test-Path -LiteralPath $filePath))) { return }
    try {
        $fs = New-Object System.Security.AccessControl.FileSecurity
        $fs.SetAccessRuleProtection($true, $false)
        $sysSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-18")
        $admSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-32-544")
        $rights = [System.Security.AccessControl.FileSystemRights]::FullControl
        $allow  = [System.Security.AccessControl.AccessControlType]::Allow
        $fs.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sysSid, $rights, $allow)))
        $fs.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($admSid, $rights, $allow)))
        [System.IO.File]::SetAccessControl($filePath, $fs)
    } catch {}
}

function Ensure-AdminOnlyProbeDir {
    try {
        if (-not (Test-Path -LiteralPath $probeDir -PathType Container)) {
            New-Item -ItemType Directory -Force -Path $probeDir | Out-Null
        }
        $ds = New-Object System.Security.AccessControl.DirectorySecurity
        $ds.SetAccessRuleProtection($true, $false)
        $sysSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-18")
        $admSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-32-544")
        $rights = [System.Security.AccessControl.FileSystemRights]::FullControl
        $inh    = [System.Security.AccessControl.InheritanceFlags]([System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit)
        $prop   = [System.Security.AccessControl.PropagationFlags]::None
        $allow  = [System.Security.AccessControl.AccessControlType]::Allow
        $ds.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sysSid, $rights, $inh, $prop, $allow)))
        $ds.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($admSid, $rights, $inh, $prop, $allow)))
        [System.IO.Directory]::SetAccessControl($probeDir, $ds)
        return $probeDir
    } catch {
        return $logDir
    }
}

try { [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::Normal } catch {}


$authToken = ""
if (Test-Path -LiteralPath $tokenPath) {
    $rawTok = Get-Content -LiteralPath $tokenPath -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
    if ($null -ne $rawTok) { $authToken = $rawTok.Trim() }
} else {
    Write-DaemonLog "WARNING: auth.token not found at $tokenPath"
}


$libDir = Join-Path $PSScriptRoot "lib"
foreach ($libFile in @("core-types.ps1", "subscriptions.ps1", "hooks-tun.ps1", "config-builders.ps1", "prober.ps1", "control-api.ps1")) {
    $libPath = Join-Path $libDir $libFile
    if (-not (Test-Path -LiteralPath $libPath)) {
        throw "Missing daemon module: $libPath"
    }
    . $libPath
}

try {
    Stop-UnityMeshProcesses
    Start-Sleep -Milliseconds 200
    Load-Subscriptions
    Load-State
    Sync-PacBypassDomains
    $hasAnySubNodes = (@(Get-AllSubscriptionNodes).Count -gt 0)
    $script:vpnStarting = ([bool]$script:state.autostart_vpn -and $hasAnySubNodes)
    Publish-StatusSnapshot
    [UnityMeshControlHttpServer]::Start(10810, $authToken)
    Write-DaemonLog "Control API listening on http://127.0.0.1:10810 (C# fast status server)"
    try {
        [UnityMeshHttpProxyShield]::Start(10813, 10894)
        Write-DaemonLog "HTTP Proxy Shield listening on 127.0.0.1:10813 -> 127.0.0.1:10894"
    } catch {
        Write-DaemonLog "WARNING: Failed to start HTTP proxy shield on :10813: $_"
    }
    Sync-AppProxyShieldPorts
    Drain-PendingStatusRequests

    if (-not $script:daemonShutdownRequested) {
        Invoke-SelfHeal
        Drain-PendingStatusRequests
    }
    if (-not $script:daemonShutdownRequested) {
        Sync-StartupApprovedState
        $null = Sync-InstalledBrowsers
        Sync-AppProxyShieldPorts
        Write-DaemonLog "Loaded state: autostart_vpn=$($script:state.autostart_vpn), apps=$($script:state.apps.Count), subs=$($script:subscriptions.Count)"

        $initFp = Get-NetFingerprint
        $script:lastHasNet = $initFp.has_net
        $script:lastNetFingerprint = $initFp.fingerprint
    }

    if (-not $script:daemonShutdownRequested) {
        if ($script:state.autostart_vpn -and (@(Get-AllSubscriptionNodes).Count -gt 0)) {
            Enable-Vpn
        } else {
            Disable-Vpn
            Apply-AllEnabledProxyHooks
        }
        $script:vpnStarting = $false
        Drain-PendingStatusRequests
    } else {
        $script:vpnStarting = $false
        Publish-StatusSnapshot
    }

    try { [UnityMeshNetWatcher]::Start() } catch {}
    $initMono = Get-MonoSec
    $lastWatchdogMono = $initMono
    $lastBrowserSyncMono = $initMono
    $lastLoopTick = Get-Date
    $lastUnbiasedSec = Get-UnbiasedSeconds
    while (-not $script:daemonShutdownRequested) {
        $now = Get-Date
        $nowMono = Get-MonoSec
        $wallJump = ($now - $lastLoopTick).TotalSeconds
        $script:lastLoopWallJumpSec = [double]$wallJump
        $curUnbiased = Get-UnbiasedSeconds
        $sleepSec = if ($lastUnbiasedSec -ge 0 -and $curUnbiased -ge 0) {
            $wallJump - ($curUnbiased - $lastUnbiasedSec)
        } else {
            $wallJump
        }
        $recentClockSync = (($nowMono - $script:lastClockSyncMono) -lt 5.0)
        if ($wallJump -ge 10 -and (-not $recentClockSync)) {
            if ($sleepSec -lt 6) {
                Write-DaemonLog "Detected CPU/scheduler stall ($([int]$wallJump)s, sleep=$([int]$sleepSec)s); keeping xray running."
                Reset-HealthProbe
                $script:healthFailCount = 0
                $script:lastHealthProbeAt = Get-Date
                $script:lastHealthProbeMono = $nowMono
            } else {
                Invoke-WakeRecovery "wake from sleep (wall=$([int]$wallJump)s, sleep=$([int]$sleepSec)s)"
            }
        }
        $lastLoopTick = Get-Date
        $lastUnbiasedSec = Get-UnbiasedSeconds

        $wakeEvt = $false
        $netEvt = $false
        try { $wakeEvt = [UnityMeshNetWatcher]::ConsumeWake() } catch {}
        try { $netEvt = [UnityMeshNetWatcher]::ConsumeNetChange(500) } catch {}

        if ($wakeEvt) {
            Invoke-WakeRecovery "system PowerMode Resume event"
            $lastLoopTick = Get-Date
            $lastUnbiasedSec = Get-UnbiasedSeconds
        } elseif ($netEvt -and (-not $script:wakeRecoveryPending)) {
            $fpEvt = Get-NetFingerprint
            if ($script:vpnEnabled -and $fpEvt.has_net -and ((-not $script:lastHasNet) -or ($fpEvt.fingerprint -ne $script:lastNetFingerprint))) {
                Invoke-NetChangeRecovery "system NetworkChange event" $fpEvt
                $lastLoopTick = Get-Date
                $lastUnbiasedSec = Get-UnbiasedSeconds
            }
            $script:lastHasNet = $fpEvt.has_net
            $script:lastNetFingerprint = $fpEvt.fingerprint
        }

        Step-WakeRecovery
        $postWakeNow = Get-Date
        $postWakeUnb = Get-UnbiasedSeconds
        if ($lastUnbiasedSec -ge 0 -and $postWakeUnb -ge 0 -and ((($postWakeNow - $lastLoopTick).TotalSeconds - ($postWakeUnb - $lastUnbiasedSec)) -lt 6.0)) {
            $lastLoopTick = $postWakeNow
            $lastUnbiasedSec = $postWakeUnb
        }

        $handledHttp = $false
        $pendingReq = $null
        while ((-not $script:daemonShutdownRequested) -and [UnityMeshControlHttpServer]::TryDequeue([ref]$pendingReq)) {
            Handle-PendingControlRequest $pendingReq
            $handledHttp = $true
        }
        if ($script:daemonShutdownRequested) { break }
        if ($handledHttp) {
            $postHttpNow = Get-Date
            $postHttpUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -lt 0 -or $postHttpUnb -lt 0 -or ((($postHttpNow - $lastLoopTick).TotalSeconds - ($postHttpUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postHttpNow
                $lastUnbiasedSec = $postHttpUnb
            }
        }

        $nowMono = Get-MonoSec
        if ($script:vpnEnabled -and (-not $script:wakeRecoveryPending)) {
            Step-HealthProbe
            $postHpNow = Get-Date
            $postHpUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -ge 0 -and $postHpUnb -ge 0 -and ((($postHpNow - $lastLoopTick).TotalSeconds - ($postHpUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postHpNow
                $lastUnbiasedSec = $postHpUnb
            }
            if ($script:lastHasNet -and ($null -eq $script:healthProbeReq) -and
                (($nowMono - $script:lastXrayStartedMono) -ge 6.0) -and
                (($nowMono - $script:lastHealthProbeMono) -ge [double]$script:healthIntervalSec)) {
                $script:lastHealthProbeAt = Get-Date
                $script:lastHealthProbeMono = $nowMono
                Start-HealthProbe
            }
        }

        if (($nowMono - $lastBrowserSyncMono) -ge 1800.0) {
            $lastBrowserSyncMono = $nowMono
            Rotate-LogFile $daemonLog 1048576
            Sync-StartupApprovedState
            $tunSigBeforeSync = Get-TunPlanSignature (Get-ActiveTunPlan)
            if (Sync-InstalledBrowsers -and $script:vpnEnabled) {
                Start-Xray $true | Out-Null
                $tunSigAfterSync = Get-TunPlanSignature (Get-ActiveTunPlan)
                if ($tunSigAfterSync -ne $tunSigBeforeSync) {
                    Sync-SingBoxAndNrpt
                }
            }
            Start-GeodataAutoUpdateIfDue
            $postBsNow = Get-Date
            $postBsUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -lt 0 -or $postBsUnb -lt 0 -or ((($postBsNow - $lastLoopTick).TotalSeconds - ($postBsUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postBsNow
                $lastUnbiasedSec = $postBsUnb
            }
        }

        if (($nowMono - $lastWatchdogMono) -ge 5.0) {
            Apply-PendingGeodataUpdate
            Refresh-NetCache
            $script:cachedSocksOk = (($null -ne $script:xrayProc -and -not $script:xrayProc.HasExited) -and (Test-SocksListening))
            if (-not [UnityMeshHttpProxyShield]::IsListening) {
                Write-DaemonLog "Watchdog: HTTP proxy shield stopped; restarting :10813..."
                try { [UnityMeshHttpProxyShield]::Start(10813, 10894) } catch {}
            }
            if ((-not [UnityMeshAppProxyShield]::IsPortListening(10808)) -or (-not [UnityMeshAppProxyShield]::IsPortListening(10812))) {
                Write-DaemonLog "Watchdog: App proxy shield slot missing (:10808/:10812); syncing..."
                Sync-AppProxyShieldPorts
            }
            if ((-not $script:domCaptureActive) -and (($nowMono - $script:lastAccessLogTrimMono) -ge 60.0)) {
                $script:lastAccessLogTrimAt = Get-Date
                $script:lastAccessLogTrimMono = $nowMono
                try {
                    if ((Test-Path -LiteralPath $xrayAccessLog) -and ((Get-Item -LiteralPath $xrayAccessLog -ErrorAction Stop).Length -gt 524288)) {
                        $tfs = $null
                        try {
                            $tfs = [System.IO.FileStream]::new($xrayAccessLog, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Write, [System.IO.FileShare]::ReadWrite)
                            $tfs.SetLength(0)
                        } finally {
                            if ($null -ne $tfs) { try { $tfs.Dispose() } catch {} }
                        }
                        $script:domCaptureStartOffset = [int64]0
                    }
                } catch {}
            }
            if ($script:vpnEnabled) {
                $curWProf = Get-ActiveProfile
                if ($null -eq $script:xrayProc -or $script:xrayProc.HasExited) {
                    $ec = if ($script:xrayProc) { $script:xrayProc.ExitCode } else { "null" }
                    Write-DaemonLog "Watchdog: xray.exe stopped (exit=$ec), restarting..."
                    $script:socksDeadStreak = 0
                    Start-Xray $true -ForceHy2Restart | Out-Null
                } elseif ($null -ne $curWProf -and $curWProf.network -eq "hy2_udp" -and ($null -eq $script:hy2Proc -or $script:hy2Proc.HasExited)) {
                    $hec = if ($script:hy2Proc) { $script:hy2Proc.ExitCode } else { "null" }
                    Write-DaemonLog "Watchdog: Hysteria2 relay stopped (exit=$hec), restarting..."
                    Start-Hy2Relay $curWProf | Out-Null
                } elseif ((-not $script:wakeRecoveryPending) -and ((Test-PortListening 10894) -and (Test-SocksListening))) {
                    $script:socksDeadStreak = 0
                    if ((-not [UnityMeshHttpProxyShield]::IsBackendReady) -or (-not [UnityMeshAppProxyShield]::IsBackendReady)) {
                        Write-DaemonLog "Watchdog: shields stuck not-ready while xray listening; re-arming SetBackendReady(true)."
                        try {
                            [UnityMeshHttpProxyShield]::SetVpnActive($true)
                            [UnityMeshHttpProxyShield]::SetBackendReady($true)
                            [UnityMeshAppProxyShield]::SetVpnActive($true)
                            [UnityMeshAppProxyShield]::SetBackendReady($true)
                        } catch {}
                    }
                } elseif (($nowMono - $script:lastXrayStartedMono) -ge 20.0) {
                    if (Test-SocksListening) {
                        $script:socksDeadStreak = 0
                    } else {
                        $script:socksDeadStreak++
                        if ($script:socksDeadStreak -ge 3) {
                            Write-DaemonLog "Watchdog: xray.exe alive (PID=$($script:xrayProc.Id)) but SOCKS :20808/:20812 unresponsive 3x; restarting..."
                            $script:socksDeadStreak = 0
                            Start-Xray $true -ForceHy2Restart | Out-Null
                        }
                    }
                }
            }
            $plan = Get-ActiveTunPlan
            if ($script:vpnEnabled -and $plan.need_singbox) {
                if ($null -eq $script:sbProc -or $script:sbProc.HasExited) {
                    if ($nowMono -ge $script:sbNextRetryMono) {
                        $ec = if ($script:sbProc) { $script:sbProc.ExitCode } else { "null" }
                        Write-DaemonLog "Watchdog: sing-box.exe stopped (exit=$ec), restarting..."
                        $sbWok = Start-SingBox $plan
                        if ($sbWok) {
                            $script:sbFailStreak = 0
                            $script:sbNextRetryMono = 0.0
                            if ($plan.full_vpn) { Add-DiscordNrpt @() -GlobalRoot } else { Add-DiscordNrpt $plan.domains }
                        } else {
                            $script:sbFailStreak++
                            $sbBackoff = [Math]::Min(60.0, [double](5 * $script:sbFailStreak))
                            $script:sbNextRetryMono = $nowMono + $sbBackoff
                            Remove-DiscordNrpt
                            Write-DaemonLog "Watchdog: sing-box restart failed (streak=$($script:sbFailStreak)); backing off ${sbBackoff}s."
                        }
                    }
                } elseif (($nowMono - $script:lastTunCleanMono) -ge 30.0) {
                    $script:lastTunCleanMono = $nowMono
                    Enforce-DiscordTunClean
                }
            }

            if ($script:vpnEnabled -and (-not $script:wakeRecoveryPending)) {
                $fp = Get-NetFingerprint
                if ($fp.has_net -and ((-not $script:lastHasNet) -or ($fp.fingerprint -ne $script:lastNetFingerprint))) {
                    Start-Sleep -Milliseconds 600
                    $fp = Get-NetFingerprint
                    if ($fp.has_net) {
                        Invoke-NetChangeRecovery "watchdog network/Wi-Fi change" $fp
                    }
                } elseif ($plan.need_singbox -and $fp.has_net -and $fp.dns -and $script:activeSingBoxLocalDns -and ($fp.dns -ne $script:activeSingBoxLocalDns)) {
                    Write-DaemonLog "Detected Wi-Fi/Router DNS change ($($script:activeSingBoxLocalDns) -> $($fp.dns)), reloading sing-box..."
                    Refresh-NetCache -Force
                    Sync-SingBoxAndNrpt
                    Flush-SystemDnsCache
                }
                $script:lastHasNet = $fp.has_net
                $script:lastNetFingerprint = $fp.fingerprint
            }
            $postWdNow = Get-Date
            $postWdUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -lt 0 -or $postWdUnb -lt 0 -or ((($postWdNow - $lastLoopTick).TotalSeconds - ($postWdUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postWdNow
                $lastUnbiasedSec = $postWdUnb
            }
            $lastWatchdogMono = Get-MonoSec
        }

        if (($nowMono - $script:lastStatusPubMono) -ge 1.0) {
            Publish-StatusSnapshot
        }

        if ($script:wakeRecoveryPending) {
            Start-Sleep -Milliseconds 50
        } else {
            Start-Sleep -Milliseconds 100
        }
    }
} finally {
    Write-DaemonLog "Shutting down UnityMeshVPN daemon..."
    try { [UnityMeshNetWatcher]::Stop() } catch {}
    try { [UnityMeshAppProxyShield]::Stop() } catch {}
    try { [UnityMeshHttpProxyShield]::Stop() } catch {}
    try { Reset-HealthProbe } catch {}
    try { [UnityMeshControlHttpServer]::Stop() } catch {}
    try {
        if ($script:geodataWorkerProc) {
            try {
                if (-not $script:geodataWorkerProc.HasExited) {
                    Stop-Process -Id $script:geodataWorkerProc.Id -Force -ErrorAction SilentlyContinue
                }
            } catch {}
            try { $script:geodataWorkerProc.Dispose() } catch {}
            $script:geodataWorkerProc = $null
        }
    } catch {}
    try { Suspend-AllProxyHooks } catch { Write-DaemonLog "WARNING: Shutdown Suspend-AllProxyHooks error: $_" }
    try { Remove-DiscordNrpt } catch { Write-DaemonLog "WARNING: Shutdown Remove-DiscordNrpt error: $_" }
    try { Stop-UnityMeshProcesses } catch { Write-DaemonLog "WARNING: Shutdown Stop-UnityMeshProcesses error: $_" }
    try { Flush-SystemDnsCache } catch { Write-DaemonLog "WARNING: Shutdown Flush-SystemDnsCache error: $_" }
}
