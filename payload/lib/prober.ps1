$script:xrayProc       = $null
$script:sbProc         = $null
$script:vpnEnabled     = $false
$script:vpnStarting    = $false
$script:daemonShutdownRequested = $false
$script:controlListener = $null
$script:xrayMode       = "stopped"
$script:connectedAt    = $null
$script:vpnServerHost  = ""
$script:vpnServerPort  = 0
$script:lastXrayStartedAt    = [DateTime]::MinValue
$script:lastXrayStartedMono  = 0.0
$script:lastWakeAt           = [DateTime]::MinValue
$script:lastWakeMono         = -10000.0
$script:lastClockSyncAt      = [DateTime]::MinValue
$script:lastClockSyncMono    = -10000.0
$script:lastHasNet           = $false
$script:lastNetFingerprint   = ""
$script:healthProbeReq       = $null
$script:healthProbeIar       = $null
$script:healthProbeResp      = $null
$script:healthProbeStream    = $null
$script:healthProbeReadIar   = $null
$script:healthProbeBuf       = $null
$script:healthProbeBytes     = 0
$script:healthProbeIsPayload = $false
$script:lastHealthProbeFailedPayload = $false
$script:healthProbeCounter   = 0
$script:healthProbeStartedAt = [DateTime]::MinValue
$script:healthProbeStartedMono = 0.0
$script:probe36kPrimaryUrl   = "https://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js"
$script:probe36kFallbackUrl  = "https://speed.cloudflare.com/__down?bytes=36864"
$script:probe36kMinBytes     = 32768
$script:domCaptureActive      = $false
$script:domCaptureStartedAt   = [DateTime]::MinValue
$script:domCaptureStartOffset = [int64]0
$script:lastAccessLogTrimAt   = [DateTime]::MinValue
$script:lastAccessLogTrimMono = 0.0
$script:healthFailCount       = 0
$script:failoverStreak        = 0
$script:healthProbeToggle     = $false
$script:lastHealthProbeAt     = [DateTime]::MinValue
$script:lastHealthProbeMono   = -10000.0
$script:healthIntervalSec     = 15
$script:healthRetryIntervalSec = 1
$script:healthProbeTimeoutMs  = 3500
$script:lastProbeRttMs        = -1
$script:lastLiveProbeRttMs    = -1
$script:highRttStreak         = 0
$script:lastDegradeSwitchAt   = [DateTime]::MinValue
$script:lastDegradeSwitchMono = -10000.0
$script:degradeRttThresholdMs     = 850
$script:degradePayloadThresholdMs = 2800
$script:degradeStreakRequired     = 3
$script:degradeCooldownSec        = 300
$script:lastLoopWallJumpSec       = 0.0
$script:socksDeadStreak       = 0
$script:profileFailStreak     = @{}
$script:profilePenaltyUntil   = @{}
$script:profilePenaltyUntilMono = @{}
$script:profileQuality        = @{}
$script:profileStableSince    = [DateTime]::MinValue
$script:profileStableSinceMono = -1.0
$script:cachedSpotifyIps      = @()
$script:cachedSpotifyIpsAtMono = -10000.0
$script:cachedSpotifyIpsNetKey = ""
$script:tcpRttCache           = @{}
$script:tcpRttCacheNetKey     = ""
$script:sbFailStreak          = 0
$script:sbNextRetryMono       = 0.0
$script:lastTunCleanMono      = 0.0

function Mark-ProfileFailed([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    $cnt = 1
    if ($script:profileFailStreak.ContainsKey($profileId)) {
        $cnt = [int]$script:profileFailStreak[$profileId] + 1
    }
    $script:profileFailStreak[$profileId] = $cnt
    $penSec = if ($cnt -eq 1) { 90 } elseif ($cnt -eq 2) { 180 } else { 360 }
    $script:profilePenaltyUntil[$profileId] = (Get-Date).AddSeconds($penSec)
    $script:profilePenaltyUntilMono[$profileId] = (Get-MonoSec) + [double]$penSec
    $script:profileStableSince = [DateTime]::MinValue
    $script:profileStableSinceMono = -1.0
    Record-ProfileProbeResult $profileId $false -1
    Write-DaemonLog "Profile penalty ($profileId): fail#$cnt -> ${penSec}s cooldown"
}

function Test-ProfilePenalized([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return $false }
    if ($script:profilePenaltyUntilMono.ContainsKey($profileId)) {
        if ((Get-MonoSec) -lt [double]$script:profilePenaltyUntilMono[$profileId]) {
            return $true
        }
    }
    return $false
}

function Clear-ProfilePenalty([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    if ($script:profilePenaltyUntil.ContainsKey($profileId)) { $script:profilePenaltyUntil.Remove($profileId) }
    if ($script:profilePenaltyUntilMono.ContainsKey($profileId)) { $script:profilePenaltyUntilMono.Remove($profileId) }
    if ($script:profileFailStreak.ContainsKey($profileId)) { $script:profileFailStreak.Remove($profileId) }
}

function Clear-AllProfilePenalties {
    $script:profileFailStreak.Clear()
    $script:profilePenaltyUntil.Clear()
    $script:profilePenaltyUntilMono.Clear()
    $script:profileStableSince = [DateTime]::MinValue
    $script:profileStableSinceMono = -1.0
}

function Record-ProfileProbeResult([string]$profileId, [bool]$ok, [int]$rttMs, [string]$kind = "race", [int]$payloadMs = -1) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    if ($null -eq $script:profileQuality) { $script:profileQuality = @{} }
    if (-not $script:profileQuality.ContainsKey($profileId)) {
        $script:profileQuality[$profileId] = @{
            ema_rtt          = 0.0
            race_rtt_ema     = 0.0
            race_payload_ema = 0.0
            health_rtt_ema   = 0.0
            ok_streak        = 0
            fail_count       = 0
            last_ok_at       = [DateTime]::MinValue
        }
    }
    $q = $script:profileQuality[$profileId]
    if ($ok) {
        $q.ok_streak = [int]$q.ok_streak + 1
        $q.last_ok_at = Get-Date
        if ($kind -eq "health") {
            if ($rttMs -gt 0) {
                if ([double]$q.health_rtt_ema -le 0.0) {
                    $q.health_rtt_ema = [double]$rttMs
                } else {
                    $q.health_rtt_ema = (0.35 * [double]$rttMs) + (0.65 * [double]$q.health_rtt_ema)
                }
            }
        } else {
            if ($rttMs -gt 0) {
                if ([double]$q.race_rtt_ema -le 0.0) {
                    $q.race_rtt_ema = [double]$rttMs
                } else {
                    $q.race_rtt_ema = (0.35 * [double]$rttMs) + (0.65 * [double]$q.race_rtt_ema)
                }
                $q.ema_rtt = [double]$q.race_rtt_ema
            }
            if ($payloadMs -gt 0) {
                if ([double]$q.race_payload_ema -le 0.0) {
                    $q.race_payload_ema = [double]$payloadMs
                } else {
                    $q.race_payload_ema = (0.35 * [double]$payloadMs) + (0.65 * [double]$q.race_payload_ema)
                }
            }
        }
    } else {
        $q.ok_streak = 0
        $q.fail_count = [int]$q.fail_count + 1
    }
}

function Test-IsBridgeNode($prof) {
    if ($null -eq $prof) { return $false }
    $txt = ([string]$prof.label) + " " + ([string]$prof.name)
    return ($txt -match '(?i)(мост|bridge|relay|транзит|transit)')
}

function Get-SmartProfileScore($prof, [int]$rttMs, [int]$payloadMs = 0) {
    if ($null -eq $prof) { return 999999 }
    $measured = [double][Math]::Max(1, $rttMs)
    if ($payloadMs -gt 0) {
        $measured += (0.35 * [double]$payloadMs)
    }
    $base = $measured
    $q = $null
    if ($null -ne $script:profileQuality -and $script:profileQuality.ContainsKey($prof.id)) {
        $q = $script:profileQuality[$prof.id]
        if ([double]$q.race_rtt_ema -gt 0.0) {
            $hist = [double]$q.race_rtt_ema
            if ([double]$q.race_payload_ema -gt 0.0) {
                $hist += (0.35 * [double]$q.race_payload_ema)
            }
            $base = (0.75 * $measured) + (0.25 * $hist)
        }
    }
    $score = $base
    if ($prof.is_sub -eq $true) {
        $uriStr = [string]$prof.uri
        if ($prof.network -eq "hy2_udp" -or $prof.scheme -eq "trojan" -or $uriStr -match '(?i)type=(xhttp|splithttp)') {
            $score -= 15.0
        }
        if ($prof.scheme -eq "vless" -and $uriStr -match '(?i)flow=xtls-rprx-vision') {
            $score += 30.0
        }
        if (Test-IsBridgeNode $prof) {
            $score += 40.0
        }
    } else {
        $tier = Get-ProfileTier $prof
        if ($tier -eq 2) { $score += 45.0 }
        elseif ($tier -eq 3) { $score += 140.0 }
        elseif ($tier -ge 4) { $score += 240.0 }
    }
    if ($null -ne $script:profileFailStreak -and $script:profileFailStreak.ContainsKey($prof.id)) {
        $score += (150.0 * [int]$script:profileFailStreak[$prof.id])
    }
    if ($null -ne $q -and [int]$q.ok_streak -ge 3) {
        $score -= 20.0
    }
    return [int][Math]::Max(1, [Math]::Round($score))
}

$script:geodataLastCheckPath  = "$base\geodata-lastcheck.txt"
$script:geodataLastResultPath = "$logDir\geodata-last-result.txt"
$script:geodataReadyDir       = "$logDir\geodata-ready"
$script:geodataWorkerScript   = "$logDir\geodata-worker.ps1"
$script:geodataWorkerProc     = $null
$script:geodataIntervalDays   = 7
$script:geodataManualPending  = $false

$script:cacheLastAt    = [DateTime]::MinValue
$script:cacheLastMono  = -10000.0
$script:cachedTunUp    = $false
$script:cachedTunMet   = 0
$script:cachedDefIface = ""
$script:cachedNrpt     = $false
$script:cachedLocalDns = "1.1.1.1"
$script:activeSingBoxLocalDns = ""

function Refresh-NetCache([switch]$Force) {
    if (-not $Force) {
        if (((Get-MonoSec) - $script:cacheLastMono) -lt 15.0) {
            return
        }
        try {
            $tunUp = $false
            foreach ($nic in [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
                if ($nic.OperationalStatus -eq [System.Net.NetworkInformation.OperationalStatus]::Up -and $nic.Name -eq "unitymesh-discord") {
                    $tunUp = $true
                    break
                }
            }
            $script:cachedTunUp = $tunUp
            if (-not $tunUp) { $script:cachedTunMet = 0 }

            $fpFast = Get-NetFingerprint
            if ($fpFast.has_net) {
                if ($fpFast.iface_name) { $script:cachedDefIface = $fpFast.iface_name }
                if ($fpFast.dns -and ($fpFast.dns -match '^\d{1,3}(\.\d{1,3}){3}$')) {
                    $script:cachedLocalDns = $fpFast.dns
                }
            }
        } catch {}
        $script:cacheLastAt = Get-Date
        $script:cacheLastMono = Get-MonoSec
        return
    }

    $tunIf = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
    $script:cachedTunUp  = ($null -ne $tunIf)
    $script:cachedTunMet = if ($script:cachedTunUp) { [int]$tunIf.InterfaceMetric } else { 0 }

    $allDefRoutes = @(Get-NetRoute -DestinationPrefix "0.0.0.0/0" -AddressFamily IPv4 -ErrorAction SilentlyContinue |
        Sort-Object { [int]$_.RouteMetric + [int]$_.InterfaceMetric })
    $defRoute = $allDefRoutes | Select-Object -First 1
    $script:cachedDefIface = if ($defRoute) { [string]$defRoute.InterfaceAlias } else { "" }

    $physRoute = $allDefRoutes | Where-Object { $_.InterfaceAlias -notmatch '(?i)(unitymesh|wintun|wireguard|happ|tap|loopback|vethernet)' } | Select-Object -First 1
    if ($null -eq $physRoute) { $physRoute = $defRoute }
    if ($physRoute) {
        $dnsObj = Get-DnsClientServerAddress -InterfaceIndex $physRoute.InterfaceIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $cand = $null
        if ($dnsObj -and $dnsObj.ServerAddresses -and $dnsObj.ServerAddresses.Count -gt 0) {
            $cand = $dnsObj.ServerAddresses | Where-Object { $_ -notmatch '^(127\.|172\.20\.0\.)' } | Select-Object -First 1
        }
        if ($cand -and ($cand -notmatch '^(127\.|172\.20\.0\.)')) {
            $script:cachedLocalDns = $cand
        } elseif ($physRoute.NextHop -and $physRoute.NextHop -ne "0.0.0.0" -and ($physRoute.NextHop -notmatch '^(127\.|172\.20\.0\.)')) {
            $script:cachedLocalDns = $physRoute.NextHop
        }
    }
    if (-not $script:cachedLocalDns -or ($script:cachedLocalDns -match '^(127\.|172\.20\.0\.)')) {
        $fpFallback = Get-NetFingerprint
        if ($fpFallback.has_net -and $fpFallback.dns -and ($fpFallback.dns -notmatch '^(127\.|172\.20\.0\.)')) {
            $script:cachedLocalDns = $fpFallback.dns
        }
    }

    $nrptRule = Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" } | Select-Object -First 1
    $script:cachedNrpt = ($null -ne $nrptRule)
    $script:cacheLastAt = Get-Date
    $script:cacheLastMono = Get-MonoSec
}

function Get-NetFingerprint {
    try {
        $routeMetricByIdx = @{}
        try {
            $fastMap = [UnityMeshFastProber]::GetDefaultIpv4RouteMetrics()
            if ($null -ne $fastMap -and $fastMap.Count -gt 0) {
                foreach ($kv in $fastMap.GetEnumerator()) {
                    $routeMetricByIdx[[int]$kv.Key] = [int]$kv.Value
                }
            }
        } catch {}
        if ($routeMetricByIdx.Count -eq 0) {
            try {
                $defRoutes = @(Get-NetRoute -DestinationPrefix "0.0.0.0/0" -AddressFamily IPv4 -ErrorAction SilentlyContinue)
                foreach ($rt in $defRoutes) {
                    $rIdx = [int]$rt.InterfaceIndex
                    $rMet = [int]$rt.RouteMetric + [int]$rt.InterfaceMetric
                    if (-not $routeMetricByIdx.ContainsKey($rIdx) -or $rMet -lt [int]$routeMetricByIdx[$rIdx]) {
                        $routeMetricByIdx[$rIdx] = $rMet
                    }
                }
            } catch {}
        }

        $nics = [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()
        $candidates = New-Object System.Collections.Generic.List[object]
        foreach ($nic in $nics) {
            if ($nic.OperationalStatus -ne [System.Net.NetworkInformation.OperationalStatus]::Up) { continue }
            if ($nic.NetworkInterfaceType -eq [System.Net.NetworkInformation.NetworkInterfaceType]::Loopback -or
                $nic.NetworkInterfaceType -eq [System.Net.NetworkInformation.NetworkInterfaceType]::Tunnel) { continue }
            $meta = ($nic.Name + " " + $nic.Description)
            if ($meta -match '(?i)(unitymesh|wintun|wireguard|happ|tap|loopback|vethernet)') { continue }

            $props = $nic.GetIPProperties()
            if ($null -eq $props) { continue }

            $gw = ""
            foreach ($g in $props.GatewayAddresses) {
                if ($g.Address -and $g.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork) {
                    $gs = $g.Address.ToString()
                    if ($gs -and $gs -ne "0.0.0.0") { $gw = $gs; break }
                }
            }
            if ([string]::IsNullOrEmpty($gw)) { continue }

            $ip = ""
            foreach ($u in $props.UnicastAddresses) {
                if ($u.Address -and $u.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork) {
                    $us = $u.Address.ToString()
                    if ($us -and $us -notmatch '^169\.254\.') { $ip = $us; break }
                }
            }

            $dns = ""
            foreach ($d in $props.DnsAddresses) {
                if ($d -and $d.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork) {
                    $ds = $d.ToString()
                    if ($ds -and $ds -notmatch '^(127\.|172\.20\.0\.)') { $dns = $ds; break }
                }
            }
            if ([string]::IsNullOrEmpty($dns)) { $dns = $gw }

            $prio = 100000
            try {
                $v4p = $props.GetIPv4Properties()
                if ($null -ne $v4p) {
                    $ifIdx = [int]$v4p.Index
                    if ($routeMetricByIdx.ContainsKey($ifIdx)) {
                        $prio = [int]$routeMetricByIdx[$ifIdx]
                    } else {
                        $prio = 50000 + $ifIdx
                    }
                }
            } catch {}

            $candidates.Add([ordered]@{
                prio        = $prio
                has_net     = $true
                fingerprint = "$($nic.Id)|$ip|$gw|$dns"
                dns         = $dns
                gateway     = $gw
                iface_name  = [string]$nic.Name
            })
        }
        if ($candidates.Count -gt 0) {
            return ($candidates | Sort-Object { $_.prio } | Select-Object -First 1)
        }
    } catch {}
    return [ordered]@{
        has_net     = $false
        fingerprint = ""
        dns         = ""
        gateway     = ""
        iface_name  = ""
    }
}

function Get-CurrentNetworkKey {
    $fp = Get-NetFingerprint
    if (-not $fp.has_net) { return "" }
    $ssid = ""
    try {
        $wlanLines = & netsh wlan show interfaces 2>$null
        foreach ($line in $wlanLines) {
            if ($line -match '^\s*SSID\s*:\s*(.+)$' -and $line -notmatch '^\s*BSSID\s*:') {
                $ssid = $Matches[1].Trim()
                break
            }
        }
    } catch {}
    $raw = "$ssid|$($fp.iface_name)|$($fp.gateway)|$($fp.dns)"
    $sha = $null
    try {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        $bytes = $utf8NoBom.GetBytes($raw)
        $hash = $sha.ComputeHash($bytes)
        $sb = New-Object System.Text.StringBuilder
        for ($i = 0; $i -lt 6; $i++) {
            [void]$sb.AppendFormat("{0:x2}", $hash[$i])
        }
        return "net_" + $sb.ToString()
    } catch {
        return ""
    } finally {
        if ($null -ne $sha) { try { $sha.Dispose() } catch {} }
    }
}

function Remember-NetworkProfile([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    if ($null -eq (Get-ProfileById $profileId)) { return }
    $netKey = Get-CurrentNetworkKey
    if ([string]::IsNullOrWhiteSpace($netKey)) { return }

    $alreadySame = ($null -ne $script:state.network_profiles -and $script:state.network_profiles.Contains($netKey) -and [string]$script:state.network_profiles[$netKey] -eq $profileId)
    $updated = [ordered]@{}
    if ($null -ne $script:state.network_profiles) {
        foreach ($k in $script:state.network_profiles.Keys) {
            if ([string]$k -ne $netKey) {
                $updated[[string]$k] = [string]$script:state.network_profiles[$k]
            }
        }
    }
    $updated[$netKey] = $profileId
    while ($updated.Count -gt 20) {
        $firstKey = $null
        foreach ($k in $updated.Keys) { $firstKey = $k; break }
        if ($null -eq $firstKey) { break }
        $updated.Remove($firstKey)
    }
    $script:state.network_profiles = $updated
    Save-State
    if (-not $alreadySame) {
        Write-DaemonLog "Remembered profile $profileId for network $netKey"
    }
}

function Test-ProxyPayload36K([string]$proxyUrl, [int]$timeoutMs = 5500) {
    foreach ($pUrl in @($script:probe36kPrimaryUrl, $script:probe36kFallbackUrl)) {
        $resp = $null
        $stream = $null
        try {
            $req = [System.Net.HttpWebRequest]::Create($pUrl)
            $req.Method = "GET"
            $req.Proxy = New-Object System.Net.WebProxy($proxyUrl)
            $req.KeepAlive = $false
            $req.AllowAutoRedirect = $false
            $req.Timeout = $timeoutMs
            $req.ReadWriteTimeout = $timeoutMs
            $resp = $req.GetResponse()
            $stream = $resp.GetResponseStream()
            $buf = New-Object byte[] 8192
            $total = 0
            $deadline = (Get-Date).AddMilliseconds($timeoutMs)
            while ((Get-Date) -lt $deadline) {
                $n = $stream.Read($buf, 0, $buf.Length)
                if ($n -le 0) { break }
                $total += $n
                if ($total -ge $script:probe36kMinBytes) { return $true }
            }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
        } finally {
            if ($null -ne $stream) { try { $stream.Close() } catch {} }
            if ($null -ne $resp) { try { $resp.Close() } catch {} }
        }
    }
    return $false
}

function Get-CapturedDomainsJson {
    $now = Get-Date
    if ($script:domCaptureActive) {
        $elapsed = ($now - $script:domCaptureStartedAt).TotalSeconds
        if ($elapsed -ge 35) {
            $script:domCaptureActive = $false
        }
    }
    $remSec = 0
    if ($script:domCaptureActive) {
        $remSec = [int][Math]::Max(0, [Math]::Ceiling(30 - ($now - $script:domCaptureStartedAt).TotalSeconds))
        if ($remSec -le 0) { $script:domCaptureActive = $false }
    }

    $stats = @{}
    $seq = 0
    $ignoreSet = @{
        "gstatic.com" = $true
        "www.gstatic.com" = $true
        "cp.cloudflare.com" = $true
        "api.ipify.org" = $true
        "speed.cloudflare.com" = $true
        "ajax.googleapis.com" = $true
    }

    if ($script:domCaptureStartedAt -gt [DateTime]::MinValue -and (Test-Path -LiteralPath $xrayAccessLog)) {
        $fs = $null
        $sr = $null
        try {
            $fs = [System.IO.FileStream]::new($xrayAccessLog, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
            $off = $script:domCaptureStartOffset
            if ($off -lt 0 -or $off -gt $fs.Length) { $off = 0 }
            [void]$fs.Seek($off, [System.IO.SeekOrigin]::Begin)
            $sr = New-Object System.IO.StreamReader($fs, [System.Text.Encoding]::UTF8)
            $rawText = $sr.ReadToEnd()
            if (-not [string]::IsNullOrEmpty($rawText)) {
                $rx = [regex]'accepted\s+(?:tcp:|udp:|http://|https://|//)?([a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+)(?::\d+|/|\s).*?\[[^\]]*(?:->|>>)\s*(proxy|direct)\]'
                foreach ($line in ($rawText -split "`n")) {
                    $m = $rx.Match($line)
                    if (-not $m.Success) { continue }
                    $dom = $m.Groups[1].Value.ToLowerInvariant().TrimEnd('.')
                    if ($dom.StartsWith("www.") -and $dom.Length -gt 4) { $dom = $dom.Substring(4) }
                    if ($dom -match '^\d+(\.\d+){3}$') { continue }
                    if ($ignoreSet.ContainsKey($dom)) { continue }
                    $rt = $m.Groups[2].Value.ToLowerInvariant()
                    $seq++
                    if ($stats.ContainsKey($dom)) {
                        $stats[$dom].route = $rt
                        $stats[$dom].count++
                        $stats[$dom].seq = $seq
                    } else {
                        $stats[$dom] = @{ domain = $dom; route = $rt; count = 1; seq = $seq }
                    }
                }
            }
        } catch {
        } finally {
            if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
            if ($null -ne $fs) { try { $fs.Dispose() } catch {} }
        }
    }

    $sorted = @($stats.Values | Sort-Object -Property seq -Descending | Select-Object -First 40)
    $itemParts = @()
    foreach ($it in $sorted) {
        $itemParts += ('{{"domain":"{0}","route":"{1}","count":{2}}}' -f (Escape-JsonAscii ([string]$it.domain)), (Escape-JsonAscii ([string]$it.route)), ([int]$it.count))
    }
    $actStr = if ($script:domCaptureActive) { "true" } else { "false" }
    return ('{{"active":{0},"remaining_sec":{1},"items":[{2}]}}' -f $actStr, $remSec, ($itemParts -join ","))
}

function Fetch-DiagTextSafe([string]$url, [string]$proxyUrl = "", [int]$timeoutMs = 4000) {
    $resp = $null
    $sr = $null
    try {
        $req = [System.Net.HttpWebRequest]::Create($url)
        $req.Method = "GET"
        if ([string]::IsNullOrWhiteSpace($proxyUrl)) {
            $req.Proxy = $null
        } else {
            $req.Proxy = New-Object System.Net.WebProxy($proxyUrl)
        }
        $req.UserAgent = "UnityMeshVPN/2.6"
        $req.KeepAlive = $false
        $req.AllowAutoRedirect = $true
        $req.Timeout = $timeoutMs
        $req.ReadWriteTimeout = $timeoutMs
        $resp = $req.GetResponse()
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream(), [System.Text.Encoding]::UTF8)
        return ($sr.ReadToEnd()).Trim()
    } catch {
        try {
            $ex = $_.Exception
            if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
            elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
        } catch {}
        return ""
    } finally {
        if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
        if ($null -ne $resp) { try { $resp.Close() } catch {} }
    }
}

function Invoke-LeakAndIpCheckJson {
    $vpnIp = ""
    $vpnLoc = ""
    if ($script:vpnEnabled -and (Test-PortListening 10813)) {
        foreach ($u in @("https://api.ipify.org", "https://icanhazip.com")) {
            $cand = (Fetch-DiagTextSafe $u "http://127.0.0.1:10813" 4000).Trim()
            if ($cand -match '^\d{1,3}(\.\d{1,3}){3}$') { $vpnIp = $cand; break }
        }
        $traceVpn = Fetch-DiagTextSafe "https://1.1.1.1/cdn-cgi/trace" "http://127.0.0.1:10813" 4000
        if ($traceVpn -match '(?m)^loc=([A-Z]{2})') {
            $vpnLoc = $Matches[1]
        }
        if ([string]::IsNullOrWhiteSpace($vpnIp) -and $traceVpn -match '(?m)^ip=([^\r\n]+)') {
            $vpnIp = $Matches[1].Trim()
        }
    }

    $directIp = ""
    foreach ($du in @("https://api.ipify.org", "https://icanhazip.com")) {
        $candDir = (Fetch-DiagTextSafe $du "" 4000).Trim()
        if ($candDir -match '^\d{1,3}(\.\d{1,3}){3}$' -and $candDir -notmatch '^(127\.|0\.)') {
            $directIp = $candDir
            break
        }
    }
    if ([string]::IsNullOrWhiteSpace($directIp)) {
        $traceDirect = Fetch-DiagTextSafe "https://1.1.1.1/cdn-cgi/trace" "" 4000
        if ($traceDirect -match '(?m)^ip=([^\r\n]+)') {
            $candDir = $Matches[1].Trim()
            if ($candDir -match '^\d{1,3}(\.\d{1,3}){3}$' -and $candDir -notmatch '^(127\.|0\.)') {
                $directIp = $candDir
            }
        }
    }

    $isFullVpn = [bool]$script:state.full_vpn
    $splitOk = if ($isFullVpn) {
        ($script:vpnEnabled -and (-not [string]::IsNullOrWhiteSpace($vpnIp)))
    } else {
        ($script:vpnEnabled -and (-not [string]::IsNullOrWhiteSpace($vpnIp)) -and (-not [string]::IsNullOrWhiteSpace($directIp)) -and ($vpnIp -ne $directIp))
    }

    $xrayDohOk = $false
    if (Test-Path -LiteralPath $xrayRuntimeCfg) {
        try {
            $xrRaw = [System.IO.File]::ReadAllText($xrayRuntimeCfg, $utf8NoBom)
            $xrayDohOk = $xrRaw.Contains("1.1.1.1/dns-query")
        } catch {}
    }
    $sbPlan = Get-ActiveTunPlan
    $sbRunning = ($null -ne $script:sbProc -and (-not $script:sbProc.HasExited))
    $sbDohOk = -not [bool]$sbPlan.need_singbox
    if ($sbRunning -and (Test-Path -LiteralPath $sbRuntimeCfg)) {
        try {
            $sbRaw = [System.IO.File]::ReadAllText($sbRuntimeCfg, $utf8NoBom)
            $sbDohOk = $sbRaw.Contains("dns-remote") -and $sbRaw.Contains('"final":"dns-remote"')
        } catch { $sbDohOk = $false }
    }
    $dohOk = ($script:vpnEnabled -and $xrayDohOk -and $sbDohOk)

    $ipv6State = "ok"
    $ipv6Note = "IPv6 неактивен — утечки нет"
    try {
        $hasGlobalV6 = @(Get-NetIPAddress -AddressFamily IPv6 -ErrorAction SilentlyContinue | Where-Object {
            $_.AddressState -eq 'Preferred' -and $_.IPAddress -and ($_.IPAddress -notmatch '^(::1|fe80:|fc|fd)')
        }).Count -gt 0
        if ($hasGlobalV6) {
            $v6Out = (& curl.exe -6 --noproxy '*' -sS --connect-timeout 2 --max-time 3 "https://api64.ipify.org" 2>$null)
            $v6Str = if ($v6Out) { ([string](@($v6Out) -join '')).Trim() } else { "" }
            if ($LASTEXITCODE -eq 0 -and $v6Str -match ':') {
                $ipv6State = "warn"
                $ipv6Note = "Прямой IPv6 активен ($v6Str)"
            } else {
                $ipv6Note = "Прямой выход по IPv6 недоступен"
            }
        }
    } catch {}

    $gsDate = "нет"
    $giDate = "нет"
    $gsPath = Join-Path $binDir "geosite.dat"
    $giPath = Join-Path $binDir "geoip.dat"
    if (Test-Path -LiteralPath $gsPath) {
        try { $gsDate = (Get-Item -LiteralPath $gsPath).LastWriteTime.ToString("dd.MM.yyyy") } catch {}
    }
    if (Test-Path -LiteralPath $giPath) {
        try { $giDate = (Get-Item -LiteralPath $giPath).LastWriteTime.ToString("dd.MM.yyyy") } catch {}
    }
    $geoUpdating = ($null -ne $script:geodataWorkerProc -and (-not $script:geodataWorkerProc.HasExited))
    $geoRes = ""
    if (Test-Path -LiteralPath $script:geodataLastResultPath) {
        try { $geoRes = ([System.IO.File]::ReadAllText($script:geodataLastResultPath, $utf8NoBom)).Trim() } catch {}
    }

    $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
    return ('{{"vpn_enabled":{0},"full_vpn":{12},"vpn_ip":"{1}","vpn_loc":"{2}","direct_ip":"{3}","split_ok":{4},"doh_ok":{5},"ipv6_state":"{6}","ipv6_note":"{7}","geosite_date":"{8}","geoip_date":"{9}","geodata_updating":{10},"geodata_result":"{11}"}}' -f `
        (& $b ([bool]$script:vpnEnabled)),
        (Escape-JsonAscii $vpnIp),
        (Escape-JsonAscii $vpnLoc),
        (Escape-JsonAscii $directIp),
        (& $b $splitOk),
        (& $b $dohOk),
        (Escape-JsonAscii $ipv6State),
        (Escape-JsonAscii $ipv6Note),
        (Escape-JsonAscii $gsDate),
        (Escape-JsonAscii $giDate),
        (& $b $geoUpdating),
        (Escape-JsonAscii $geoRes),
        (& $b $isFullVpn))
}

function Test-ProfileLive($prof) {
    $freePorts = @([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 10898, 10935))
    $probePort = if ($freePorts.Count -gt 0) { [int]$freePorts[0] } else { 10898 }
    $pDir = Ensure-AdminOnlyProbeDir
    $probeCfg = Join-Path $pDir "probe.json"
    $p = $null
    $ok = $false
    try {
        if ($prof.network -eq "hy2_udp") {
            $cfgJson = Build-Hy2SingBoxConfigJson $prof 0 $probePort
            [System.IO.File]::WriteAllText($probeCfg, $cfgJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $probeCfg
            $p = Start-Process -FilePath $sbExe `
                -ArgumentList @("run", "-c", $probeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -PassThru
        } else {
            $built = Build-XrayOutboundsForProfile $prof
            if ([string]$built.prof.id -ne [string]$prof.id) { return $false }

            $cfgJson = '{{"log":{{"loglevel":"none"}},"inbounds":[{{"tag":"probe-http","listen":"127.0.0.1","port":{0},"protocol":"http"}}],"outbounds":{1},"routing":{{"domainStrategy":"AsIs","rules":[{{"type":"field","inboundTag":["probe-http"],"outboundTag":"proxy"}}]}} }}' -f `
                $probePort, $built.outboundsJson
            [System.IO.File]::WriteAllText($probeCfg, $cfgJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $probeCfg

            $p = Start-Process -FilePath $xrayExe `
                -ArgumentList @("run", "-c", $probeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -PassThru
        }
        if ($null -eq $p) { return $false }

        $deadline = (Get-Date).AddSeconds(3)
        while ((Get-Date) -lt $deadline) {
            if ($p.HasExited) { break }
            if (Test-PortListening $probePort) { break }
            Start-Sleep -Milliseconds 60
        }
        if (-not $p.HasExited -and (Test-PortListening $probePort)) {
            foreach ($probeUrl in @("http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204")) {
                try {
                    $req = [System.Net.HttpWebRequest]::Create($probeUrl)
                    $req.Method = "GET"
                    $req.Proxy = New-Object System.Net.WebProxy("http://127.0.0.1:$probePort")
                    $req.KeepAlive = $false
                    $req.AllowAutoRedirect = $false
                    $req.Timeout = 3500
                    $req.ReadWriteTimeout = 3500
                    $sw = [System.Diagnostics.Stopwatch]::StartNew()
                    $resp = $req.GetResponse()
                    $sw.Stop()
                    if ($null -ne $resp) {
                        $resp.Close()
                        if (Test-ProxyPayload36K "http://127.0.0.1:$probePort" 5500) {
                            $ok = $true
                            $script:lastLiveProbeRttMs = [int][Math]::Max(1, $sw.ElapsedMilliseconds)
                        } else {
                            Write-DaemonLog "Profile $($prof.id) passed 204 but failed 36KB payload check (possible TSPU cutoff)"
                        }
                        break
                    }
                } catch {
                    if ($_.Exception -is [System.Net.WebException] -and $null -ne $_.Exception.Response) {
                        try { $_.Exception.Response.Close() } catch {}
                    }
                }
            }
        }
    } catch {
        $ok = $false
    } finally {
        if ($null -ne $p) {
            if (-not $p.HasExited) {
                Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
                try { $p.WaitForExit(1500) | Out-Null } catch {}
            }
            try { $p.Dispose() } catch {}
        }
        if (Test-Path -LiteralPath $probeCfg) {
            Remove-Item -LiteralPath $probeCfg -Force -ErrorAction SilentlyContinue
        }
    }
    return $ok
}

function Get-ProfileTier($prof) {
    if ($null -eq $prof) { return 3 }
    return 1
}

function Select-FastestProfileParallel([array]$candidates, [int]$timeoutMs = 7500, [switch]$ReturnAll, [int]$SplitDepth = 0) {
    $validCands = @($candidates | Where-Object { $null -ne $_ })
    if ($validCands.Count -eq 0) {
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }
    if ($validCands.Count -eq 1 -and ((-not $ReturnAll) -or ($SplitDepth -gt 0))) {
        $onlyCand = $validCands[0]
        if (Test-ProfileLive $onlyCand) {
            $rtt1 = [int]$script:lastLiveProbeRttMs
            Record-ProfileProbeResult $onlyCand.id $true $rtt1 "race" -1
            if ($onlyCand.is_sub -eq $true) { $onlyCand.rtt_ms = $rtt1 }
            $t1 = Get-ProfileTier $onlyCand
            $s1 = Get-SmartProfileScore $onlyCand $rtt1 0
            $singleEntry = @{ prof = $onlyCand; rtt = $rtt1; payload_ms = -1; tier = $t1; score = $s1 }
            if ($ReturnAll) {
                $singleMap = @{}
                $singleMap[[string]$onlyCand.id] = $singleEntry
                return @{ winner = $singleEntry; results = $singleMap }
            }
            return $singleEntry
        }
        Record-ProfileProbeResult $onlyCand.id $false -1 "race" -1
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }

    $freePorts = @([UnityMeshFastProber]::FindFreeLoopbackPorts($validCands.Count, 10898, 10965))
    if ($freePorts.Count -eq 0) {
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }

    $xrayInbounds = New-Object System.Collections.Generic.List[object]
    $xrayOutbounds = New-Object System.Collections.Generic.List[object]
    $xrayRules = New-Object System.Collections.Generic.List[object]
    $hy2Inbounds = New-Object System.Collections.Generic.List[object]
    $hy2Outbounds = New-Object System.Collections.Generic.List[object]
    $hy2Rules = New-Object System.Collections.Generic.List[object]
    $raceSlots = New-Object System.Collections.Generic.List[object]

    $portIdx = 0
    $k = 0
    foreach ($cand in $validCands) {
        if ($portIdx -ge $freePorts.Count) { break }
        $probePort = [int]$freePorts[$portIdx]
        if ($cand.network -eq "hy2_udp") {
            try {
                $hy2Ob = Build-Hy2SingBoxOutboundObject $cand ("hy2-" + $k)
                if ($null -eq $hy2Ob) { continue }
                $inTag = "http-in-" + $k
                $hy2Inbounds.Add([ordered]@{ type = "http"; tag = $inTag; listen = "127.0.0.1"; listen_port = $probePort })
                $hy2Outbounds.Add($hy2Ob)
                $hy2Rules.Add([ordered]@{ inbound = [string[]]@($inTag); outbound = ("hy2-" + $k) })
                $raceSlots.Add(@{ prof = $cand; port = $probePort })
                $portIdx++
                $k++
            } catch {}
        } else {
            try {
                $xOb = Build-SubXrayOutboundObject $cand ("proxy-" + $k)
                if ($null -eq $xOb) { continue }
                $inTag = "probe-in-" + $k
                $xrayInbounds.Add([ordered]@{ tag = $inTag; listen = "127.0.0.1"; port = $probePort; protocol = "http" })
                $xrayOutbounds.Add($xOb)
                $xrayRules.Add([ordered]@{ type = "field"; inboundTag = [string[]]@($inTag); outboundTag = ("proxy-" + $k) })
                $raceSlots.Add(@{ prof = $cand; port = $probePort })
                $portIdx++
                $k++
            } catch {}
        }
    }

    if ($raceSlots.Count -eq 0) {
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }

    $pDir = Ensure-AdminOnlyProbeDir
    $probeUid = "$SplitDepth" + "_" + [Guid]::NewGuid().ToString("N").Substring(0, 6)
    $xrayProbeCfg = Join-Path $pDir "probe_xray_multi_$probeUid.json"
    $xrayProbeOutLog = Join-Path $pDir "probe_xray_multi_$probeUid.out.log"
    $xrayProbeErrLog = Join-Path $pDir "probe_xray_multi_$probeUid.err.log"
    $hy2ProbeCfg = Join-Path $pDir "probe_hy2_multi_$probeUid.json"
    $hy2ProbeErrLog = Join-Path $pDir "probe_hy2_multi_$probeUid.err.log"
    $xrayProbeProc = $null
    $hy2ProbeProc = $null
    $xrayPrematureExit = $false
    $hy2PrematureExit = $false
    $winner = $null
    $completedById = @{}
    $completed = New-Object System.Collections.ArrayList

    try {
        if ($xrayInbounds.Count -gt 0) {
            $xrayOutbounds.Add([ordered]@{ tag = "direct"; protocol = "freedom" })
            $xrayObj = [ordered]@{
                log       = [ordered]@{ loglevel = "error" }
                inbounds  = [object[]]$xrayInbounds.ToArray()
                outbounds = [object[]]$xrayOutbounds.ToArray()
                routing   = [ordered]@{
                    domainStrategy = "AsIs"
                    rules          = [object[]]$xrayRules.ToArray()
                }
            }
            $xrayJson = ($xrayObj | ConvertTo-Json -Depth 14 -Compress)
            [System.IO.File]::WriteAllText($xrayProbeCfg, $xrayJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $xrayProbeCfg
            $xrayProbeProc = Start-Process -FilePath $xrayExe `
                -ArgumentList @("run", "-c", $xrayProbeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -RedirectStandardOutput $xrayProbeOutLog `
                -RedirectStandardError $xrayProbeErrLog `
                -PassThru
        }
        if ($hy2Inbounds.Count -gt 0) {
            $sbObj = [ordered]@{
                log       = [ordered]@{ level = "warn" }
                inbounds  = [object[]]$hy2Inbounds.ToArray()
                outbounds = [object[]]$hy2Outbounds.ToArray()
                route     = [ordered]@{
                    rules = [object[]]$hy2Rules.ToArray()
                    final = [string]$hy2Outbounds[0].tag
                }
            }
            $sbJson = ($sbObj | ConvertTo-Json -Depth 12 -Compress)
            [System.IO.File]::WriteAllText($hy2ProbeCfg, $sbJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $hy2ProbeCfg
            $hy2ProbeProc = Start-Process -FilePath $sbExe `
                -ArgumentList @("run", "-c", $hy2ProbeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -RedirectStandardError $hy2ProbeErrLog `
                -PassThru
        }

        [int[]]$portsArr = @($raceSlots | ForEach-Object { [int]$_.port })
        $raceRaw = [UnityMeshFastProber]::RaceHttpProxies(
            $portsArr,
            $script:probe36kPrimaryUrl,
            $script:probe36kFallbackUrl,
            "http://www.gstatic.com/generate_204",
            "https://www.gstatic.com/generate_204",
            [int]$script:probe36kMinBytes,
            $timeoutMs,
            1100
        )

        for ($i = 0; $i -lt $raceSlots.Count; $i++) {
            $cleanRtt = if ($null -ne $raceRaw -and ($i * 2) -lt $raceRaw.Count) { [int]$raceRaw[$i * 2] } else { -1 }
            $payloadMs = if ($null -ne $raceRaw -and ($i * 2 + 1) -lt $raceRaw.Count) { [int]$raceRaw[$i * 2 + 1] } else { -1 }
            $cand = $raceSlots[$i].prof
            if ($cleanRtt -gt 0 -and $payloadMs -gt 0) {
                Record-ProfileProbeResult $cand.id $true $cleanRtt "race" $payloadMs
                if ($cand.is_sub -eq $true) { $cand.rtt_ms = $cleanRtt }
                $tier = Get-ProfileTier $cand
                $score = Get-SmartProfileScore $cand $cleanRtt $payloadMs
                $entry = @{ prof = $cand; rtt = $cleanRtt; payload_ms = $payloadMs; tier = $tier; score = $score }
                [void]$completed.Add($entry)
                $completedById[[string]$cand.id] = $entry
            }
        }

        if ($completed.Count -gt 0) {
            $sortedWins = @($completed | Sort-Object @{ Expression = { [int]$_.score } }, @{ Expression = { [int]$_.rtt } })
            $winner = $sortedWins[0]
            Write-DaemonLog "Parallel race compared $($completed.Count)/$($raceSlots.Count) contenders; winner=$($winner.prof.id) rtt=$($winner.rtt)ms payload=$($winner.payload_ms)ms score=$($winner.score)"
        }
    } catch {
        Write-DaemonLog "WARNING: Select-FastestProfileParallel exception: $_"
    } finally {
        if ($null -ne $xrayProbeProc) {
            if ($xrayProbeProc.HasExited) {
                $xrayPrematureExit = $true
                $errSnippet = ""
                try {
                    if (Test-Path -LiteralPath $xrayProbeErrLog) {
                        $errRaw = ([System.IO.File]::ReadAllText($xrayProbeErrLog, [System.Text.Encoding]::UTF8) -replace '[\r\n\t]+', ' ').Trim()
                        if ($errRaw.Length -gt 350) { $errRaw = $errRaw.Substring(0, 350) + "..." }
                        $errSnippet = $errRaw
                    }
                } catch {}
                try { Write-DaemonLog "WARNING: Parallel race xray.exe exited prematurely (depth=$SplitDepth, code=$($xrayProbeProc.ExitCode)) stderr='$errSnippet'" } catch {}
            } else {
                Stop-Process -Id $xrayProbeProc.Id -Force -ErrorAction SilentlyContinue
                try { $xrayProbeProc.WaitForExit(800) | Out-Null } catch {}
            }
            try { $xrayProbeProc.Dispose() } catch {}
        }
        if ($null -ne $hy2ProbeProc) {
            if ($hy2ProbeProc.HasExited) {
                $hy2PrematureExit = $true
                $errSnippetSb = ""
                try {
                    if (Test-Path -LiteralPath $hy2ProbeErrLog) {
                        $errRawSb = ([System.IO.File]::ReadAllText($hy2ProbeErrLog, [System.Text.Encoding]::UTF8) -replace '[\r\n\t]+', ' ').Trim()
                        if ($errRawSb.Length -gt 350) { $errRawSb = $errRawSb.Substring(0, 350) + "..." }
                        $errSnippetSb = $errRawSb
                    }
                } catch {}
                try { Write-DaemonLog "WARNING: Parallel race sing-box.exe exited prematurely (depth=$SplitDepth, code=$($hy2ProbeProc.ExitCode)) stderr='$errSnippetSb'" } catch {}
            } else {
                Stop-Process -Id $hy2ProbeProc.Id -Force -ErrorAction SilentlyContinue
                try { $hy2ProbeProc.WaitForExit(800) | Out-Null } catch {}
            }
            try { $hy2ProbeProc.Dispose() } catch {}
        }
        foreach ($tmpProbeFile in @($xrayProbeCfg, $xrayProbeOutLog, $xrayProbeErrLog, $hy2ProbeCfg, $hy2ProbeErrLog)) {
            if (Test-Path -LiteralPath $tmpProbeFile) {
                Remove-Item -LiteralPath $tmpProbeFile -Force -ErrorAction SilentlyContinue
            }
        }
    }

    if (($completed.Count -eq 0) -and ($validCands.Count -gt 1) -and ($SplitDepth -lt 4) -and ($xrayPrematureExit -or $hy2PrematureExit)) {
        $mid = [int][Math]::Floor($validCands.Count / 2)
        if ($mid -gt 0 -and $mid -lt $validCands.Count) {
            Write-DaemonLog "Parallel race binary-split fallback (depth=$SplitDepth, n=$($validCands.Count) -> $mid + $($validCands.Count - $mid))"
            $leftCands = @($validCands[0..($mid - 1)])
            $rightCands = @($validCands[$mid..($validCands.Count - 1)])
            $leftRes = Select-FastestProfileParallel $leftCands $timeoutMs -ReturnAll:$ReturnAll -SplitDepth ($SplitDepth + 1)
            $rightRes = Select-FastestProfileParallel $rightCands $timeoutMs -ReturnAll:$ReturnAll -SplitDepth ($SplitDepth + 1)
            if ($ReturnAll) {
                $mergedResults = @{}
                $allSplitWins = New-Object System.Collections.ArrayList
                foreach ($half in @($leftRes, $rightRes)) {
                    if ($null -ne $half -and $null -ne $half.results) {
                        foreach ($k in $half.results.Keys) {
                            $mergedResults[$k] = $half.results[$k]
                            [void]$allSplitWins.Add($half.results[$k])
                        }
                    }
                }
                $bestSplit = $null
                if ($allSplitWins.Count -gt 0) {
                    $bestSplit = @($allSplitWins | Sort-Object @{ Expression = { [int]$_.score } }, @{ Expression = { [int]$_.rtt } })[0]
                }
                return @{ winner = $bestSplit; results = $mergedResults }
            }
            $pairWins = New-Object System.Collections.ArrayList
            if ($null -ne $leftRes) { [void]$pairWins.Add($leftRes) }
            if ($null -ne $rightRes) { [void]$pairWins.Add($rightRes) }
            if ($pairWins.Count -gt 0) {
                return @($pairWins | Sort-Object @{ Expression = { [int]$_.score } }, @{ Expression = { [int]$_.rtt } })[0]
            }
            return $null
        }
    }

    if ($ReturnAll) {
        return @{ winner = $winner; results = $completedById }
    }
    return $winner
}

function Sync-SystemClockIfSkewed {
    if (((Get-MonoSec) - $script:lastClockSyncMono) -lt 120.0) { return $false }
    $script:lastClockSyncAt = Get-Date
    $script:lastClockSyncMono = Get-MonoSec
    foreach ($url in @("http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204")) {
        $resp = $null
        try {
            $req = [System.Net.HttpWebRequest]::Create($url)
            $req.Method = "HEAD"
            $req.Proxy = $null
            $req.KeepAlive = $false
            $req.AllowAutoRedirect = $false
            $req.Timeout = 3000
            $req.ReadWriteTimeout = 3000
            $resp = [System.Net.HttpWebResponse]$req.GetResponse()
            $dateHdr = $resp.Headers["Date"]
            if (-not [string]::IsNullOrWhiteSpace($dateHdr)) {
                [DateTimeOffset]$srvDto = [DateTimeOffset]::MinValue
                if ([DateTimeOffset]::TryParse($dateHdr, [System.Globalization.CultureInfo]::InvariantCulture, [System.Globalization.DateTimeStyles]::AssumeUniversal, [ref]$srvDto)) {
                    $srvUtc = $srvDto.UtcDateTime
                    $locUtc = [DateTime]::UtcNow
                    $diffSec = [Math]::Abs(($srvUtc - $locUtc).TotalSeconds)
                    if ($diffSec -gt 30 -and $srvUtc.Year -ge 2025) {
                        $newLocal = $srvUtc.ToLocalTime()
                        Set-Date -Date $newLocal | Out-Null
                        $script:lastClockSyncMono = Get-MonoSec
                        Write-DaemonLog (("Fixed system clock skew ({0:F0}s): " -f $diffSec) + $locUtc.ToString("o") + " -> " + $srvUtc.ToString("o"))
                        return $true
                    }
                    return $false
                }
            }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
        } finally {
            if ($null -ne $resp) { try { $resp.Close() } catch {} }
        }
    }
    return $false
}

function Test-NodesTcpFast([array]$nodes, [int]$timeoutMs = 1400, [switch]$ForceProbe) {
    $res = @{}
    if (-not $nodes -or $nodes.Count -eq 0) { return $res }

    $curNetKey = Get-CurrentNetworkKey
    if ($curNetKey -ne $script:tcpRttCacheNetKey) {
        $script:tcpRttCache = @{}
        $script:tcpRttCacheNetKey = $curNetKey
    }
    $nowMono = Get-MonoSec

    $tcpNodes = New-Object System.Collections.Generic.List[object]
    foreach ($n in $nodes) {
        if ($null -eq $n) { continue }
        if ($n.network -eq "hy2_udp") {
            if ($null -eq $n.rtt_ms -or [int]$n.rtt_ms -eq 0) { $n.rtt_ms = -1 }
            $res[$n.id] = [int]$n.rtt_ms
            continue
        }
        $cacheKey = (([string]$n.host).Trim('[', ']').ToLowerInvariant()) + ":" + ([int]$n.port)
        if ((-not $ForceProbe) -and $script:tcpRttCache.ContainsKey($cacheKey)) {
            $cachedEntry = $script:tcpRttCache[$cacheKey]
            if ($null -ne $cachedEntry -and (($nowMono - [double]$cachedEntry.ts) -lt 180.0)) {
                $cachedMs = [int]$cachedEntry.rtt
                $n.rtt_ms = $cachedMs
                $res[$n.id] = $cachedMs
                continue
            }
        }
        $tcpNodes.Add($n)
    }
    if ($tcpNodes.Count -eq 0) { return $res }

    $socksPort = 0
    $sbBypassProc = $null
    $pDir = Ensure-AdminOnlyProbeDir
    $cfgPath = Join-Path $pDir "probe_tcp_bypass_sb.json"
    try {
        if ([bool]$script:state.full_vpn -and $script:vpnEnabled -and ($null -ne $script:sbProc -and (-not $script:sbProc.HasExited))) {
            $freePorts = @([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 10898, 10965))
            if ($freePorts.Count -gt 0 -and [int]$freePorts[0] -gt 0) {
                $pSocks = [int]$freePorts[0]
                $dnsIp = if ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$') { $script:cachedLocalDns } else { "1.1.1.1" }
                $cfgObj = [ordered]@{
                    log       = [ordered]@{ level = "error" }
                    dns       = [ordered]@{
                        servers = @( [ordered]@{ tag = "dns-local"; type = "udp"; server = $dnsIp; server_port = 53 } )
                        final   = "dns-local"
                    }
                    inbounds  = @( [ordered]@{ type = "socks"; tag = "socks-probe"; listen = "127.0.0.1"; listen_port = $pSocks } )
                    outbounds = @( [ordered]@{ type = "direct"; tag = "direct" } )
                    route     = [ordered]@{
                        auto_detect_interface   = $true
                        default_domain_resolver = "dns-local"
                        final                   = "direct"
                    }
                }
                [System.IO.File]::WriteAllText($cfgPath, ($cfgObj | ConvertTo-Json -Depth 8 -Compress), $utf8NoBom)
                $sbBypassProc = Start-Process -FilePath $sbExe `
                    -ArgumentList @("run", "-c", $cfgPath) `
                    -WorkingDirectory $binDir `
                    -WindowStyle Hidden `
                    -PassThru
                $dlMono = (Get-MonoSec) + 2.0
                while ((Get-MonoSec) -lt $dlMono) {
                    if ($null -eq $sbBypassProc -or $sbBypassProc.HasExited) { break }
                    if (Test-PortListening $pSocks) {
                        $socksPort = $pSocks
                        break
                    }
                    Start-Sleep -Milliseconds 30
                }
            }
        }

        $cnt = $tcpNodes.Count
        $hostsArr = New-Object string[] $cnt
        $portsArr = New-Object int[] $cnt
        for ($i = 0; $i -lt $cnt; $i++) {
            $hostsArr[$i] = ([string]$tcpNodes[$i].host).Trim('[', ']')
            $portsArr[$i] = [int]$tcpNodes[$i].port
        }
        $rtts = [UnityMeshFastProber]::ProbeTcpBatch($hostsArr, $portsArr, $timeoutMs, $socksPort)
        $doneMono = Get-MonoSec
        for ($i = 0; $i -lt $cnt; $i++) {
            $ms = if ($null -ne $rtts -and $i -lt $rtts.Count) { [int]$rtts[$i] } else { -1 }
            $tcpNodes[$i].rtt_ms = $ms
            $res[$tcpNodes[$i].id] = $ms
            $ck = ($hostsArr[$i].ToLowerInvariant()) + ":" + $portsArr[$i]
            $script:tcpRttCache[$ck] = @{ rtt = $ms; ts = $doneMono }
        }
    } catch {
        Write-DaemonLog "WARNING: Test-NodesTcpFast exception: $_"
        foreach ($tn in $tcpNodes) {
            if (-not $res.ContainsKey($tn.id)) {
                $tn.rtt_ms = -1
                $res[$tn.id] = -1
            }
        }
    } finally {
        if ($null -ne $sbBypassProc) {
            if (-not $sbBypassProc.HasExited) {
                Stop-Process -Id $sbBypassProc.Id -Force -ErrorAction SilentlyContinue
                try { $sbBypassProc.WaitForExit(800) | Out-Null } catch {}
            }
            try { $sbBypassProc.Dispose() } catch {}
        }
        if (Test-Path -LiteralPath $cfgPath) {
            Remove-Item -LiteralPath $cfgPath -Force -ErrorAction SilentlyContinue
        }
    }
    return $res
}

function Get-AutoSelectableNodes([array]$nodes, [string]$excludeNodeId = "", [bool]$ignorePenalties = $false) {
    if (-not $nodes -or $nodes.Count -eq 0) { return @() }
    $blockedCountries = @("RU","BY","CN","IR","KP","AQ")

    $pool = @($nodes | Where-Object {
        $null -ne $_ -and
        $_.id -ne $excludeNodeId -and
        ($ignorePenalties -or (-not (Test-ProfilePenalized $_.id))) -and
        (-not [bool]$_.is_ru) -and
        ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
    })
    if ($pool.Count -gt 0) { return $pool }

    $pool = @($nodes | Where-Object {
        $null -ne $_ -and
        $_.id -ne $excludeNodeId -and
        (-not [bool]$_.is_ru) -and
        ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
    })
    if ($pool.Count -gt 0) { return $pool }

    if (-not [string]::IsNullOrEmpty($excludeNodeId)) {
        $pool = @($nodes | Where-Object {
            $null -ne $_ -and
            ($ignorePenalties -or (-not (Test-ProfilePenalized $_.id))) -and
            (-not [bool]$_.is_ru) -and
            ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
        })
        if ($pool.Count -gt 0) { return $pool }

        $pool = @($nodes | Where-Object {
            $null -ne $_ -and
            (-not [bool]$_.is_ru) -and
            ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
        })
        if ($pool.Count -gt 0) { return $pool }
    }

    $pool = @($nodes | Where-Object {
        $null -ne $_ -and
        $_.id -ne $excludeNodeId -and
        ($ignorePenalties -or (-not (Test-ProfilePenalized $_.id)))
    })
    if ($pool.Count -gt 0) { return $pool }

    $pool = @($nodes | Where-Object { $null -ne $_ -and $_.id -ne $excludeNodeId })
    if ($pool.Count -gt 0) { return $pool }

    return @($nodes | Where-Object { $null -ne $_ })
}

function Select-DiverseSubCandidates([array]$activePool, [int]$maxCount = 12) {
    $cands = New-Object System.Collections.ArrayList
    $seenIds = @{}
    if (-not $activePool -or $activePool.Count -eq 0) { return $cands }

    $euFastCountries = @("NL","DE","FI","SE","PL","EE","LV","LT","CZ","AT","CH","FR","GB","NO","DK","EU")

    # Bucket 1 (<=2): proven fast performers from prior race probes
    $proven = @($activePool | Where-Object {
        $null -ne $script:profileQuality -and
        $script:profileQuality.ContainsKey($_.id) -and
        [double]$script:profileQuality[$_.id].race_rtt_ema -gt 0.0 -and
        [double]$script:profileQuality[$_.id].race_rtt_ema -le 550.0 -and
        [int]$script:profileQuality[$_.id].ok_streak -ge 1 -and
        ($null -eq $script:profileFailStreak -or (-not $script:profileFailStreak.ContainsKey($_.id)) -or [int]$script:profileFailStreak[$_.id] -le 0)
    } | Sort-Object { [double]$script:profileQuality[$_.id].race_rtt_ema })
    $provenAdded = 0
    foreach ($pn in $proven) {
        if ($provenAdded -ge 2 -or $cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($pn.id)) {
            [void]$cands.Add($pn)
            $seenIds[$pn.id] = $true
            $provenAdded++
        }
    }

    # Bucket 2 (<=5): fastest EU non-Vision, non-Bridge, non-Hy2 (max 2 per country; -10 tie-breaker for xhttp/trojan)
    $euNonVision = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and
        $_.network -ne "hy2_udp" -and
        (-not (Test-IsBridgeNode $_)) -and
        (-not ($_.scheme -eq "vless" -and [string]$_.uri -match '(?i)flow=xtls-rprx-vision')) -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object {
        $tb = if ($_.scheme -eq "trojan" -or [string]$_.uri -match '(?i)type=(xhttp|splithttp)') { -10 } else { 0 }
        [int]$_.rtt_ms + $tb
    })
    $countryCnt = @{}
    $b2Added = 0
    foreach ($dn in $euNonVision) {
        if ($b2Added -ge 5 -or $cands.Count -ge $maxCount) { break }
        if ($seenIds.ContainsKey($dn.id)) { continue }
        $cKey = ([string]$dn.country).ToUpperInvariant()
        $cc = if ($countryCnt.ContainsKey($cKey)) { [int]$countryCnt[$cKey] } else { 0 }
        if ($cc -lt 2) {
            [void]$cands.Add($dn)
            $seenIds[$dn.id] = $true
            $countryCnt[$cKey] = $cc + 1
            $b2Added++
        }
    }

    # Bucket 3 (<=3): fastest EU Vision/Reality (max 2 per country)
    $euVision = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and
        $_.network -ne "hy2_udp" -and
        (-not (Test-IsBridgeNode $_)) -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant()) -and
        ($_.scheme -eq "vless" -and [string]$_.uri -match '(?i)(flow=xtls-rprx-vision|security=reality)')
    } | Sort-Object { [int]$_.rtt_ms })
    $visCountryCnt = @{}
    $b3Added = 0
    foreach ($vn in $euVision) {
        if ($b3Added -ge 3 -or $cands.Count -ge $maxCount) { break }
        if ($seenIds.ContainsKey($vn.id)) { continue }
        $cKey = ([string]$vn.country).ToUpperInvariant()
        $cc = if ($visCountryCnt.ContainsKey($cKey)) { [int]$visCountryCnt[$cKey] } else { 0 }
        if ($cc -lt 2) {
            [void]$cands.Add($vn)
            $seenIds[$vn.id] = $true
            $visCountryCnt[$cKey] = $cc + 1
            $b3Added++
        }
    }

    # Bucket 4 (<=1): fastest EU hy2_udp
    $euHy2 = @($activePool | Where-Object {
        $_.network -eq "hy2_udp" -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object {
        if ([int]$_.rtt_ms -gt 0) { [int]$_.rtt_ms } else { 65 }
    })
    foreach ($hn in $euHy2) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($hn.id)) {
            [void]$cands.Add($hn)
            $seenIds[$hn.id] = $true
            break
        }
    }

    # Bucket 5 (<=1): fastest EU Bridge/Relay
    $euBridges = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and
        (Test-IsBridgeNode $_) -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object { [int]$_.rtt_ms })
    foreach ($bn in $euBridges) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($bn.id)) {
            [void]$cands.Add($bn)
            $seenIds[$bn.id] = $true
            break
        }
    }

    # Bucket 6: backfill EU reachable -> non-EU reachable -> remaining
    $euReach = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object { [int]$_.rtt_ms })
    foreach ($rn in $euReach) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($rn.id)) {
            [void]$cands.Add($rn)
            $seenIds[$rn.id] = $true
        }
    }

    $nonEuReach = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and ($euFastCountries -notcontains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object { [int]$_.rtt_ms })
    foreach ($rn in $nonEuReach) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($rn.id)) {
            [void]$cands.Add($rn)
            $seenIds[$rn.id] = $true
        }
    }

    foreach ($fn in $activePool) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($fn.id)) {
            [void]$cands.Add($fn)
            $seenIds[$fn.id] = $true
        }
    }
    return $cands
}

function Select-WorkingSubAutoProfile([string]$subId, [string]$reason, [string]$excludeNodeId = "") {
    $sub = Get-SubscriptionById $subId
    if ($null -eq $sub -or $null -eq $sub.nodes -or $sub.nodes.Count -eq 0) { return $false }
    $activePool = @(Get-AutoSelectableNodes @($sub.nodes) $excludeNodeId)
    if ($activePool.Count -eq 0) { return $false }

    $null = Test-NodesTcpFast @($activePool) 1300
    $cands = @(Select-DiverseSubCandidates @($activePool) 12)
    if ($cands.Count -eq 0) { return $false }
    $win = Select-FastestProfileParallel @($cands) 7500
    if ($null -eq $win -or $null -eq $win.prof) {
        $seenWave1 = @{}
        foreach ($c in $cands) { $seenWave1[$c.id] = $true }
        $euWave2 = @("NL","DE","FI","SE","PL","EE","LV","LT","CZ","AT","CH","FR","GB","NO","DK","EU")
        $wave2 = @($activePool | Where-Object {
            (-not $seenWave1.ContainsKey($_.id)) -and ([int]$_.rtt_ms -gt 0 -or $_.network -eq "hy2_udp")
        } | Sort-Object {
            $prio = if ([int]$_.rtt_ms -gt 0) { [int]$_.rtt_ms } else { 80 }
            if ($euWave2 -contains ([string]$_.country).ToUpperInvariant()) { $prio -= 120 }
            if (Test-IsBridgeNode $_) { $prio -= 60 }
            $prio
        } | Select-Object -First 10)
        if ($wave2.Count -gt 0) {
            Write-DaemonLog "Subscription auto-select wave 1 had no winner; trying wave 2 ($($wave2.Count) fallback nodes)"
            $win = Select-FastestProfileParallel @($wave2) 7500
        }
    }
    if ($null -ne $win -and $null -ne $win.prof) {
        $script:lastProbeRttMs = [int]$win.rtt
        Clear-ProfilePenalty $win.prof.id
        $script:profileStableSince = Get-Date
        $script:profileStableSinceMono = Get-MonoSec
        $script:state.active_profile = $win.prof.id
        if ($win.prof.host) { $script:vpnServerHost = [string]$win.prof.host }
        Save-State
        Write-DaemonLog "Selected smartest subscription node ($($win.prof.id), $($win.rtt)ms, score=$($win.score)): $reason"
        return $true
    }
    return $false
}

function Select-WorkingAllSubsAutoProfile([string]$reason, [string]$excludeNodeId = "") {
    $allNodes = @(Get-AllSubscriptionNodes)
    if ($allNodes.Count -eq 0) { return $false }
    $activePool = @(Get-AutoSelectableNodes @($allNodes) $excludeNodeId)
    if ($activePool.Count -eq 0) { return $false }

    $null = Test-NodesTcpFast @($activePool) 1300
    $cands = @(Select-DiverseSubCandidates @($activePool) 12)
    if ($cands.Count -eq 0) { return $false }
    $win = Select-FastestProfileParallel @($cands) 7500
    if ($null -eq $win -or $null -eq $win.prof) {
        $seenWave1 = @{}
        foreach ($c in $cands) { $seenWave1[$c.id] = $true }
        $euWave2 = @("NL","DE","FI","SE","PL","EE","LV","LT","CZ","AT","CH","FR","GB","NO","DK","EU")
        $wave2 = @($activePool | Where-Object {
            (-not $seenWave1.ContainsKey($_.id)) -and ([int]$_.rtt_ms -gt 0 -or $_.network -eq "hy2_udp")
        } | Sort-Object {
            $prio = if ([int]$_.rtt_ms -gt 0) { [int]$_.rtt_ms } else { 80 }
            if ($euWave2 -contains ([string]$_.country).ToUpperInvariant()) { $prio -= 120 }
            if (Test-IsBridgeNode $_) { $prio -= 60 }
            $prio
        } | Select-Object -First 10)
        if ($wave2.Count -gt 0) {
            Write-DaemonLog "All-subscriptions auto-select wave 1 had no winner; trying wave 2 ($($wave2.Count) fallback nodes)"
            $win = Select-FastestProfileParallel @($wave2) 7500
        }
    }
    if ($null -ne $win -and $null -ne $win.prof) {
        $script:lastProbeRttMs = [int]$win.rtt
        Clear-ProfilePenalty $win.prof.id
        $script:profileStableSince = Get-Date
        $script:profileStableSinceMono = Get-MonoSec
        $script:state.active_profile = $win.prof.id
        if ($win.prof.host) { $script:vpnServerHost = [string]$win.prof.host }
        Save-State
        Remember-NetworkProfile $win.prof.id
        Write-DaemonLog "Selected smartest subscription node ($($win.prof.id), $($win.rtt)ms, score=$($win.score)): $reason"
        return $true
    }
    return $false
}

function Select-WorkingProfile([string]$reason, [bool]$preferDifferent, [bool]$allowSameFirst = $false, [bool]$ignoreRemembered = $false) {
    if ($ignoreRemembered) {
        $script:profilePenaltyUntil = @{}
        $script:profilePenaltyUntilMono = @{}
        $script:profileFailStreak = @{}
    }
    $allNodes = @(Get-AllSubscriptionNodes)
    if ($allNodes.Count -eq 0) {
        Write-DaemonLog "WARNING: No subscription nodes available ($reason)."
        return $false
    }
    $cur = Get-ActiveProfile
    $curId = if ($cur) { [string]$cur.id } else { "" }
    $pref = [string]$script:state.preferred_profile
    if ($pref -and $pref -ne "auto") {
        if ($pref.StartsWith("sub_auto_")) {
            $subId = $pref.Substring(9)
            $subObjCheck = Get-SubscriptionById $subId
            $exclId = if ($preferDifferent -and $cur -and $cur.sub_id -eq $subId -and $subObjCheck -and $subObjCheck.nodes.Count -gt 1) { $curId } else { "" }
            if (Select-WorkingSubAutoProfile $subId $reason $exclId) {
                return $true
            }
            Write-DaemonLog "WARNING: Subscription auto-select ($subId) found no working node ($reason); falling back to all subscriptions."
        } else {
            $pinned = Get-ProfileById $pref
            if ($null -ne $pinned) {
                if (Test-ProfileLive $pinned) {
                    $script:lastProbeRttMs = $script:lastLiveProbeRttMs
                    if ($script:state.active_profile -ne $pinned.id) {
                        $script:state.active_profile = $pinned.id
                        Save-State
                    }
                    if ($pinned.host) { $script:vpnServerHost = [string]$pinned.host }
                    Write-DaemonLog "Verified pinned VPN node ($($pinned.id)): $reason"
                    return $true
                }
                if ($pinned.sub_id) {
                    if (Select-WorkingSubAutoProfile $pinned.sub_id "failover from $($pinned.id): $reason" $pinned.id) {
                        return $true
                    }
                }
                $fpClock = Get-NetFingerprint
                if ($fpClock.has_net -and (Sync-SystemClockIfSkewed)) {
                    if (Test-ProfileLive $pinned) {
                        $script:lastProbeRttMs = $script:lastLiveProbeRttMs
                        if ($script:state.active_profile -ne $pinned.id) {
                            $script:state.active_profile = $pinned.id
                            Save-State
                        }
                        if ($pinned.host) { $script:vpnServerHost = [string]$pinned.host }
                        Write-DaemonLog "Verified pinned VPN node ($($pinned.id)) after clock sync: $reason"
                        return $true
                    }
                }
                if (Select-WorkingAllSubsAutoProfile "emergency failover from $($pinned.id): $reason" $pinned.id) {
                    return $true
                }
                if ($script:state.active_profile -ne $pinned.id) {
                    $script:state.active_profile = $pinned.id
                    Save-State
                }
                Write-DaemonLog "WARNING: Pinned VPN node ($($pinned.id)) failed probe ($reason) and no emergency fallback succeeded; keeping pinned node."
                return $false
            }
            $script:state.preferred_profile = "auto"
            Save-State
        }
    }

    $exclAuto = if ($preferDifferent -and (-not $allowSameFirst) -and $allNodes.Count -gt 1) { $curId } else { "" }
    if (-not $ignoreRemembered -and -not $preferDifferent) {
        $netKey = Get-CurrentNetworkKey
        if (-not [string]::IsNullOrWhiteSpace($netKey) -and $null -ne $script:state.network_profiles -and $script:state.network_profiles.Contains($netKey)) {
            $memId = [string]$script:state.network_profiles[$netKey]
            $memProf = Get-ProfileById $memId
            $blockedMemCountries = @("RU","BY","CN","IR","KP","AQ")
            $memIsBlocked = ($null -ne $memProf) -and (([bool]$memProf.is_ru) -or ($blockedMemCountries -contains ([string]$memProf.country).ToUpperInvariant()))
            if ($null -ne $memProf -and (-not $memIsBlocked) -and (-not (Test-ProfilePenalized $memProf.id))) {
                Write-DaemonLog "Checking remembered subscription node $($memProf.id) for network $netKey"
                if (Test-ProfileLive $memProf) {
                    Record-ProfileProbeResult $memProf.id $true ([int]$script:lastLiveProbeRttMs) "race" -1
                    if ([int]$script:lastLiveProbeRttMs -le 750) {
                        $script:lastProbeRttMs = $script:lastLiveProbeRttMs
                        Clear-ProfilePenalty $memProf.id
                        $script:profileStableSince = Get-Date
                        $script:profileStableSinceMono = Get-MonoSec
                        if ($memProf.id -ne $curId) {
                            $script:state.active_profile = $memProf.id
                            Save-State
                        }
                        if ($memProf.host) { $script:vpnServerHost = [string]$memProf.host }
                        Remember-NetworkProfile $memProf.id
                        Write-DaemonLog "Verified remembered subscription node ($($memProf.id), $($script:lastLiveProbeRttMs)ms): $reason"
                        return $true
                    }
                    Write-DaemonLog "Remembered node $($memProf.id) is slow ($($script:lastLiveProbeRttMs)ms); racing subscriptions for faster route"
                } else {
                    Mark-ProfileFailed $memProf.id
                    if ($allNodes.Count -gt 1) { $exclAuto = $memProf.id }
                }
            }
        }
    }

    if (Select-WorkingAllSubsAutoProfile $reason $exclAuto) {
        return $true
    }
    if (-not [string]::IsNullOrEmpty($exclAuto)) {
        if (Select-WorkingAllSubsAutoProfile "$reason (retry including $exclAuto)" "") {
            return $true
        }
    }
    Write-DaemonLog "WARNING: No working subscription node found during probe ($reason); keeping $curId"
    return $false
}

function Try-SwitchToFasterProfile([int]$currentRtt) {
    if (-not $script:vpnEnabled) { return $false }
    $pref = [string]$script:state.preferred_profile
    $isSubAuto = ($pref -and $pref.StartsWith("sub_auto_"))
    if ($pref -and $pref -ne "auto" -and (-not $isSubAuto)) { return $false }

    $cur = Get-ActiveProfile
    if ($null -eq $cur) { return $false }
    $pool = @()
    if ($isSubAuto) {
        $subId = $pref.Substring(9)
        $sub = Get-SubscriptionById $subId
        if ($null -eq $sub -or $null -eq $sub.nodes) { return $false }
        $pool = @(Get-AutoSelectableNodes @($sub.nodes) $cur.id)
    } else {
        $allNodes = @(Get-AllSubscriptionNodes)
        $pool = @(Get-AutoSelectableNodes @($allNodes) $cur.id)
    }
    $pool = @($pool | Where-Object { $_.id -ne $cur.id })
    if ($pool.Count -eq 0) { return $false }

    $null = Test-NodesTcpFast @($pool) 1200
    $alts = @(Select-DiverseSubCandidates @($pool) 11)
    if ($alts.Count -eq 0) { return $false }

    $raceCands = New-Object System.Collections.ArrayList
    [void]$raceCands.Add($cur)
    foreach ($a in $alts) {
        if ($raceCands.Count -ge 12) { break }
        if ($a.id -ne $cur.id) { [void]$raceCands.Add($a) }
    }

    $raceOut = Select-FastestProfileParallel @($raceCands) 7500 -ReturnAll
    $results = if ($null -ne $raceOut -and $null -ne $raceOut.results) { $raceOut.results } else { @{} }
    $curRes = if ($results.ContainsKey([string]$cur.id)) { $results[[string]$cur.id] } else { $null }
    $altWins = @($results.Values | Where-Object { $null -ne $_ -and $_.prof.id -ne $cur.id } | Sort-Object @{ Expression = { [int]$_.score } }, @{ Expression = { [int]$_.rtt } })

    if ($altWins.Count -gt 0) {
        $bestAlt = $altWins[0]
        $bestProf = $bestAlt.prof
        $bestRtt = [int]$bestAlt.rtt
        $bestScore = [int]$bestAlt.score
        $shouldSwitch = $false
        if ($null -eq $curRes) {
            $shouldSwitch = $true
        } else {
            $curRaceRtt = [int]$curRes.rtt
            $curRaceScore = [int]$curRes.score
            $rttWin = ($bestRtt -gt 0 -and $bestRtt -le [int][Math]::Round(0.60 * [double]$curRaceRtt) -and (($curRaceRtt - $bestRtt) -ge 250))
            $scoreWin = ($bestScore -gt 0 -and $bestScore -le [int][Math]::Round(0.65 * [double]$curRaceScore) -and (($curRaceScore - $bestScore) -ge 250))
            if ($rttWin -or $scoreWin) { $shouldSwitch = $true }
        }

        if ($shouldSwitch) {
            Clear-ProfilePenalty $bestProf.id
            $script:profileStableSince = Get-Date
            $script:profileStableSinceMono = Get-MonoSec
            $script:state.active_profile = $bestProf.id
            if ($bestProf.host) { $script:vpnServerHost = [string]$bestProf.host }
            Save-State
            Remember-NetworkProfile $bestProf.id
            $curRaceInfo = if ($curRes) { "$($curRes.rtt)ms/score=$($curRes.score)" } else { "failed" }
            Write-DaemonLog "Smart failover (degraded): $($cur.id) (health=${currentRtt}ms, race=${curRaceInfo}) -> $($bestProf.id) (${bestRtt}ms/score=${bestScore})"
            Start-Xray $true | Out-Null
            if ([bool]$script:state.full_vpn) {
                Sync-SingBoxAndNrpt
            } else {
                Flush-SystemDnsCache
            }
            $script:lastProbeRttMs = $bestRtt
            return $true
        }
        $curRaceInfo2 = if ($curRes) { "$($curRes.rtt)ms/score=$($curRes.score)" } else { "failed" }
        Write-DaemonLog "Degraded probe (${currentRtt}ms on $($cur.id)): keeping active node (cur=${curRaceInfo2}, best alt=$($bestProf.id) ${bestRtt}ms/score=${bestScore})"
        return $false
    }

    Write-DaemonLog "Degraded probe (${currentRtt}ms on $($cur.id)): keeping active node (no faster alternative)"
    return $false
}

function Stop-ByExactPath([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return }
    $stoppedIds = @{}
    $hadUnresolved = $false
    try {
        $procName = [System.IO.Path]::GetFileNameWithoutExtension($exePath)
        if (-not [string]::IsNullOrWhiteSpace($procName)) {
            $procs = [System.Diagnostics.Process]::GetProcessesByName($procName)
            foreach ($pr in $procs) {
                $pPath = ""
                try { $pPath = [string]$pr.MainModule.FileName } catch {
                    try { $pPath = [string]$pr.Path } catch {}
                }
                if ([string]::IsNullOrWhiteSpace($pPath)) {
                    $hadUnresolved = $true
                } elseif ([string]::Equals($pPath, $exePath, [System.StringComparison]::OrdinalIgnoreCase)) {
                    $stoppedIds[[int]$pr.Id] = $true
                    Write-DaemonLog "Stopping process PID=$($pr.Id) ($exePath)"
                    try { $pr.Kill() } catch {}
                    try { [void]$pr.WaitForExit(1000) } catch {}
                }
                try { $pr.Dispose() } catch {}
            }
        }
    } catch {
        $hadUnresolved = $true
    }
    if ($stoppedIds.Count -eq 0 -or $hadUnresolved) {
        try {
            $leafFilterName = ([System.IO.Path]::GetFileName($exePath)).Replace("'", "''")
            Get-CimInstance Win32_Process -Filter ("Name='" + $leafFilterName + "'") -ErrorAction SilentlyContinue | Where-Object {
                $_.ExecutablePath -and [string]::Equals([string]$_.ExecutablePath, $exePath, [System.StringComparison]::OrdinalIgnoreCase) -and (-not $stoppedIds.ContainsKey([int]$_.ProcessId))
            } | ForEach-Object {
                $stoppedIds[[int]$_.ProcessId] = $true
                Write-DaemonLog "Stopping process (WMI fallback) PID=$($_.ProcessId) ($exePath)"
                Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
            }
        } catch {}
    }
}

function Stop-UnityMeshProcesses {
    if ($script:sbProc) {
        try {
            if (-not $script:sbProc.HasExited) {
                Stop-Process -Id $script:sbProc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {}
        try { $script:sbProc.Dispose() } catch {}
    }
    if ($script:hy2Proc) {
        try {
            if (-not $script:hy2Proc.HasExited) {
                Stop-Process -Id $script:hy2Proc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {}
        try { $script:hy2Proc.Dispose() } catch {}
    }
    if ($script:xrayProc) {
        try {
            if (-not $script:xrayProc.HasExited) {
                Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {}
        try { $script:xrayProc.Dispose() } catch {}
    }
    Stop-ByExactPath $sbExe
    Stop-ByExactPath $xrayExe
    $script:sbProc = $null
    $script:hy2Proc = $null
    $script:hy2ActiveConfigJson = ""
    $script:xrayProc = $null
    $script:xrayMode = "stopped"
}

function Test-PortListening([int]$port) {
    $tcp = $null
    $iar = $null
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $iar = $tcp.BeginConnect("127.0.0.1", $port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(150)) {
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

function Test-SocksListening {
    return ((Test-PortListening 20808) -and (Test-PortListening 20812))
}

function Start-Xray([bool]$vpnOn, [switch]$ForceHy2Restart) {
    $mode = if ($vpnOn) { "proxy" } else { "direct" }
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        [UnityMeshAppProxyShield]::BeginRecovery()
    } catch {}
    Sync-AppProxyShieldPorts
    $curProf = Get-ActiveProfile
    if ($vpnOn -and $null -eq $curProf) {
        Write-DaemonLog "WARNING: Aborting Start-Xray because no subscription server is configured."
        $script:xrayMode = "stopped"
        Set-DaemonError "no_subscription_nodes" "Нет серверов подписки"
        return $null
    }
    if ($vpnOn -and $curProf.network -eq "hy2_udp") {
        $hy2Ok = Start-Hy2Relay $curProf -ForceRestart:$ForceHy2Restart
        if ($null -eq $hy2Ok) {
            Write-DaemonLog "ERROR: Aborting Start-Xray because Hysteria2 relay failed to start."
            $script:xrayMode = "stopped"
            Set-DaemonError "hy2_start_failed" "Не удалось запустить Hysteria2 relay"
            return $null
        }
    } else {
        Stop-Hy2Relay
    }
    $configPath = Prepare-XrayRuntimeConfig $vpnOn
    if ([string]::IsNullOrWhiteSpace($configPath)) {
        Write-DaemonLog "ERROR: Aborting Start-Xray because runtime config could not be prepared (mode=$mode)."
        $script:xrayMode = "stopped"
        Stop-Hy2Relay
        Set-DaemonError "xray_config_failed" "Не удалось собрать конфиг xray (mode=$mode)"
        return $null
    }
    if ($script:xrayProc) {
        try {
            if (-not $script:xrayProc.HasExited) {
                Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
                try { [void]$script:xrayProc.WaitForExit(1000) } catch {}
            }
        } catch {}
        try { $script:xrayProc.Dispose() } catch {}
        $script:xrayProc = $null
    }
    Stop-ByExactPath $xrayExe
    $stopDeadlineMono = (Get-MonoSec) + 1.8
    while ((Get-MonoSec) -lt $stopDeadlineMono) {
        if ((-not (Test-PortListening 10894)) -and (-not (Test-PortListening 20808)) -and (-not (Test-PortListening 20812))) { break }
        Start-Sleep -Milliseconds 30
    }

    Rotate-LogFile "$logDir\xray.log" 2097152
    Rotate-LogFile "$logDir\xray.err.log" 2097152

    $p = $null
    try {
        $p = Start-Process -FilePath $xrayExe `
            -ArgumentList @("run", "-c", $configPath) `
            -WorkingDirectory $binDir `
            -WindowStyle Hidden `
            -RedirectStandardOutput "$logDir\xray.log" `
            -RedirectStandardError "$logDir\xray.err.log" `
            -PassThru
    } catch {
        Write-DaemonLog "ERROR: Failed to launch xray.exe: $_"
        $p = $null
    }
    if ($null -eq $p) {
        $script:xrayProc = $null
        $script:xrayMode = "stopped"
        $script:cachedSocksOk = $false
        Stop-Hy2Relay
        Set-DaemonError "xray_launch_failed" "Не удалось запустить xray.exe"
        return $null
    }
    try { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal } catch {}
    $script:xrayProc = $p
    $script:xrayMode = $mode
    $nowMono = Get-MonoSec
    $script:lastXrayStartedAt = Get-Date
    $script:lastXrayStartedMono = $nowMono
    $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 6))
    $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 6)
    $script:profileStableSince = Get-Date
    $script:profileStableSinceMono = $nowMono
    $script:socksDeadStreak = 0
    Write-DaemonLog "Started xray.exe PID=$($p.Id) mode=$mode"

    $deadlineMono = (Get-MonoSec) + 12.0
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ($p.HasExited) {
            $ecEarly = $p.ExitCode
            Write-DaemonLog "ERROR: xray.exe exited prematurely with code $ecEarly"
            $script:xrayMode = "stopped"
            $script:cachedSocksOk = $false
            try { $p.Dispose() } catch {}
            $script:xrayProc = $null
            Stop-Hy2Relay
            Set-DaemonError "xray_exited_early" "xray.exe завершился (код $ecEarly)"
            return $null
        }
        if ((Test-PortListening 10894) -and (Test-PortListening 20808) -and (Test-PortListening 20812)) {
            if (-not $p.HasExited) {
                try {
                    [UnityMeshHttpProxyShield]::SetVpnActive($vpnOn)
                    [UnityMeshHttpProxyShield]::SetBackendReady($vpnOn)
                    [UnityMeshAppProxyShield]::SetVpnActive($vpnOn)
                    [UnityMeshAppProxyShield]::SetBackendReady($vpnOn)
                } catch {}
                $script:cachedSocksOk = $true
                if ($vpnOn) { Clear-DaemonError }
                Publish-StatusSnapshot
                Write-DaemonLog "xray.exe listening (mode=$mode)"
                return $p
            }
        }
        Start-Sleep -Milliseconds 30
    }
    Write-DaemonLog "WARNING: Timed out waiting for 127.0.0.1:10894/20808/20812; killing hung xray.exe."
    try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
    try { $p.Dispose() } catch {}
    $script:xrayProc = $null
    $script:xrayMode = "stopped"
    $script:cachedSocksOk = $false
    Stop-Hy2Relay
    Set-DaemonError "xray_exited_early" "Таймаут запуска локальных портов xray"
    return $null
}

function Reset-HealthProbe {
    if ($null -ne $script:healthProbeStream) {
        try { $script:healthProbeStream.Close() } catch {}
    }
    if ($null -ne $script:healthProbeResp) {
        try { $script:healthProbeResp.Close() } catch {}
    }
    if ($null -ne $script:healthProbeReq) {
        try { $script:healthProbeReq.Abort() } catch {}
    }
    $script:healthProbeReq = $null
    $script:healthProbeIar = $null
    $script:healthProbeResp = $null
    $script:healthProbeStream = $null
    $script:healthProbeReadIar = $null
    $script:healthProbeBuf = $null
    $script:healthProbeBytes = 0
    $script:healthProbeIsPayload = $false
    $script:healthProbeStartedAt = [DateTime]::MinValue
    $script:healthProbeStartedMono = 0.0
}

function Test-TcpPortFast([string]$targetHost, [int]$targetPort) {
    if ([string]::IsNullOrWhiteSpace($targetHost) -or $targetPort -le 0) { return $false }
    $tcp = $null
    $iar = $null
    try {
        $hClean = $targetHost.Trim('[', ']')
        [System.Net.IPAddress]$ipParsed = $null
        if ([System.Net.IPAddress]::TryParse($hClean, [ref]$ipParsed)) {
            $tcp = New-Object System.Net.Sockets.TcpClient($ipParsed.AddressFamily)
            $iar = $tcp.BeginConnect($ipParsed, $targetPort, $null, $null)
        } else {
            try {
                $tcp = New-Object System.Net.Sockets.TcpClient([System.Net.Sockets.AddressFamily]::InterNetworkV6)
                $tcp.Client.DualMode = $true
            } catch {
                if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
                $tcp = New-Object System.Net.Sockets.TcpClient
            }
            $iar = $tcp.BeginConnect($hClean, $targetPort, $null, $null)
        }
        if ($iar.AsyncWaitHandle.WaitOne(1000)) {
            $tcp.EndConnect($iar)
            return $true
        }
    } catch {
    } finally {
        if ($null -ne $iar) { try { $iar.AsyncWaitHandle.Close() } catch {} }
        if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
    }
    return $false
}

function Test-VpnServerReachable {
    $targets = New-Object System.Collections.ArrayList
    $seenTargets = @{}
    $addTarget = {
        param([string]$h, [int]$p)
        if ([string]::IsNullOrWhiteSpace($h) -or $p -le 0) { return }
        $hc = $h.Trim('[', ']')
        $k = $hc + ":" + $p
        if (-not $seenTargets.ContainsKey($k)) {
            $seenTargets[$k] = $true
            [void]$targets.Add(@{ h = $hc; p = $p })
        }
    }

    & $addTarget $script:vpnServerHost ([int]$script:vpnServerPort)
    $actProf = Get-ActiveProfile
    if ($null -ne $actProf -and $actProf.host) {
        & $addTarget ([string]$actProf.host) ([int]$actProf.port)
    }
    & $addTarget "1.1.1.1" 443
    & $addTarget "8.8.8.8" 443
    if ([bool]$script:state.full_vpn -and ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$') -and ($script:cachedLocalDns -ne "1.1.1.1") -and ($script:cachedLocalDns -notmatch '^(127\.|172\.20\.0\.)')) {
        & $addTarget $script:cachedLocalDns 53
    }

    $slots = New-Object System.Collections.ArrayList
    $ok = $false
    try {
        foreach ($tgt in $targets) {
            $tcp = $null
            try {
                [System.Net.IPAddress]$ipParsed = $null
                if ([System.Net.IPAddress]::TryParse([string]$tgt.h, [ref]$ipParsed)) {
                    $tcp = New-Object System.Net.Sockets.TcpClient($ipParsed.AddressFamily)
                    $iar = $tcp.BeginConnect($ipParsed, [int]$tgt.p, $null, $null)
                } else {
                    try {
                        $tcp = New-Object System.Net.Sockets.TcpClient([System.Net.Sockets.AddressFamily]::InterNetworkV6)
                        $tcp.Client.DualMode = $true
                    } catch {
                        if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
                        $tcp = New-Object System.Net.Sockets.TcpClient
                    }
                    $iar = $tcp.BeginConnect([string]$tgt.h, [int]$tgt.p, $null, $null)
                }
                [void]$slots.Add(@{ tcp = $tcp; iar = $iar; done = $false })
            } catch {
                if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
            }
        }
        if ($slots.Count -eq 0) { return $false }

        $deadlineMono = (Get-MonoSec) + 1.5
        while ((Get-MonoSec) -lt $deadlineMono) {
            $pending = 0
            foreach ($s in $slots) {
                if ($s.done) { continue }
                if ($s.iar.IsCompleted) {
                    $s.done = $true
                    try {
                        $s.tcp.EndConnect($s.iar)
                        $ok = $true
                        break
                    } catch {}
                } else {
                    $pending++
                }
            }
            if ($ok -or $pending -eq 0) { break }
            Start-Sleep -Milliseconds 25
        }
    } finally {
        foreach ($s in $slots) {
            try { $s.iar.AsyncWaitHandle.Close() } catch {}
            try { $s.tcp.Close() } catch {}
        }
    }
    return $ok
}

function Test-ActiveTunnelFast {
    foreach ($url in @("http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204")) {
        try {
            $req = [System.Net.HttpWebRequest]::Create($url)
            $req.Method = "GET"
            $req.Proxy = New-Object System.Net.WebProxy("http://127.0.0.1:10894")
            $req.KeepAlive = $false
            $req.AllowAutoRedirect = $false
            $req.Timeout = 3500
            $req.ReadWriteTimeout = 3500
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $resp = $req.GetResponse()
            $sw.Stop()
            if ($null -ne $resp) { $resp.Close() }
            $script:lastProbeRttMs = [int][Math]::Max(1, $sw.ElapsedMilliseconds)
            return $true
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
        }
    }
    return $false
}

function Start-HealthProbe {
    Reset-HealthProbe
    try {
        $script:healthProbeCounter++
        $isPayload = ((($script:healthProbeCounter % 10) -eq 0) -or $script:lastHealthProbeFailedPayload)
        $script:healthProbeIsPayload = $isPayload
        $script:healthProbeBytes = 0
        if ($isPayload) {
            $url = $script:probe36kPrimaryUrl
            $toMs = 6000
        } else {
            $script:healthProbeToggle = -not $script:healthProbeToggle
            $url = if ($script:healthProbeToggle) { "http://cp.cloudflare.com/generate_204" } else { "http://www.gstatic.com/generate_204" }
            $toMs = $script:healthProbeTimeoutMs
        }
        $req = [System.Net.HttpWebRequest]::Create($url)
        $req.Method = "GET"
        $req.Proxy = New-Object System.Net.WebProxy("http://127.0.0.1:10894")
        $req.KeepAlive = $false
        $req.AllowAutoRedirect = $false
        $req.Timeout = $toMs
        $req.ReadWriteTimeout = $toMs
        $script:healthProbeReq = $req
        $script:healthProbeStartedAt = Get-Date
        $script:healthProbeStartedMono = Get-MonoSec
        $script:healthProbeIar = $req.BeginGetResponse($null, $null)
    } catch {
        Reset-HealthProbe
    }
}

function Test-IsHealthProbeStallArtifact([int]$probeMs, [double]$maxWaitSec, [double]$lastWallJumpSec) {
    if ($lastWallJumpSec -ge 2.5) { return $true }
    $maxPlausibleMs = [int][Math]::Round(($maxWaitSec + 2.5) * 1000.0)
    if ($probeMs -gt $maxPlausibleMs) { return $true }
    return $false
}

function Step-HealthProbe {
    if ($null -eq $script:healthProbeReq) { return }
    if ($null -eq $script:healthProbeIar -and $null -eq $script:healthProbeReadIar) { return }
    $done = $false
    $ok = $false
    $maxWaitSec = if ($script:healthProbeIsPayload) { 6.0 } else { 4.0 }
    if ($null -ne $script:healthProbeIar -and $script:healthProbeIar.IsCompleted) {
        try {
            $resp = $script:healthProbeReq.EndGetResponse($script:healthProbeIar)
            $script:healthProbeIar = $null
            if ($script:healthProbeIsPayload -and $null -ne $resp) {
                $script:healthProbeResp = $resp
                $script:healthProbeStream = $resp.GetResponseStream()
                $script:healthProbeBuf = New-Object byte[] 16384
                $script:healthProbeReadIar = $script:healthProbeStream.BeginRead($script:healthProbeBuf, 0, $script:healthProbeBuf.Length, $null, $null)
            } else {
                $done = $true
                if ($null -ne $resp) { $resp.Close() }
                $ok = $true
            }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
            $done = $true
            $ok = $false
        }
    }
    if (-not $done -and $null -ne $script:healthProbeReadIar) {
        $chunkIter = 0
        while (-not $done -and $null -ne $script:healthProbeReadIar -and $script:healthProbeReadIar.IsCompleted -and $chunkIter -lt 64) {
            $chunkIter++
            try {
                $n = $script:healthProbeStream.EndRead($script:healthProbeReadIar)
                $script:healthProbeReadIar = $null
                if ($n -gt 0) {
                    $script:healthProbeBytes += $n
                }
                if ($script:healthProbeBytes -ge $script:probe36kMinBytes) {
                    $done = $true
                    $ok = $true
                } elseif ($n -le 0) {
                    $done = $true
                    $ok = $false
                } else {
                    $script:healthProbeReadIar = $script:healthProbeStream.BeginRead($script:healthProbeBuf, 0, $script:healthProbeBuf.Length, $null, $null)
                }
            } catch {
                $done = $true
                $ok = $false
            }
        }
    }
    if (-not $done -and $script:healthProbeStartedMono -gt 0 -and (((Get-MonoSec) - $script:healthProbeStartedMono) -ge $maxWaitSec)) {
        $done = $true
        $ok = $false
        try { $script:healthProbeReq.Abort() } catch {}
    }

    if (-not $done) { return }
    $nowMono = Get-MonoSec
    $probeMs = if ($script:healthProbeStartedMono -gt 0) {
        [int][Math]::Max(1, [Math]::Round(($nowMono - $script:healthProbeStartedMono) * 1000.0))
    } else {
        -1
    }
    $wasPayload = $script:healthProbeIsPayload
    Reset-HealthProbe

    if ($ok) {
        $script:healthFailCount = 0
        $script:failoverStreak = 0
        $script:lastHealthProbeFailedPayload = $false
        if (Test-IsHealthProbeStallArtifact $probeMs $maxWaitSec $script:lastLoopWallJumpSec) {
            $script:highRttStreak = 0
            if ($probeMs -ge 10000) {
                Write-DaemonLog "Health probe timing (${probeMs}ms) ignored as main-loop stall artifact"
            }
            return
        }
        if ((-not $wasPayload) -or $script:lastProbeRttMs -le 0) {
            $script:lastProbeRttMs = $probeMs
        }
        if ($script:profileStableSinceMono -le 0) {
            $script:profileStableSince = Get-Date
            $script:profileStableSinceMono = $nowMono
        }
        $curProfObj = Get-ActiveProfile
        if ($null -ne $curProfObj) {
            Record-ProfileProbeResult $curProfObj.id $true $probeMs "health" -1
            if (($nowMono - $script:profileStableSinceMono) -ge 90.0 -and $probeMs -lt 900) {
                Clear-ProfilePenalty $curProfObj.id
            }
        }
        $prefMode = [string]$script:state.preferred_profile
        $isAutoMode = ($prefMode -eq "" -or $prefMode -eq "auto" -or $prefMode.StartsWith("sub_auto_"))
        $isDegradedHit = (((-not $wasPayload) -and $probeMs -ge $script:degradeRttThresholdMs) -or ($wasPayload -and $probeMs -ge $script:degradePayloadThresholdMs))
        if ($isAutoMode -and $isDegradedHit) {
            if ($script:lastLoopWallJumpSec -ge 3.0) {
                Write-DaemonLog "Health probe high latency (${probeMs}ms) ignored due to loop wall jump ($([Math]::Round($script:lastLoopWallJumpSec, 1))s)"
            } else {
                $script:highRttStreak++
                if ($script:highRttStreak -ge $script:degradeStreakRequired -and (($nowMono - $script:lastDegradeSwitchMono) -ge [double]$script:degradeCooldownSec)) {
                    $script:highRttStreak = 0
                    $script:lastDegradeSwitchAt = Get-Date
                    $script:lastDegradeSwitchMono = $nowMono
                    $null = Try-SwitchToFasterProfile $probeMs
                } elseif ($script:highRttStreak -lt $script:degradeStreakRequired) {
                    $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 4))
                    $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 4)
                }
            }
        } else {
            $script:highRttStreak = 0
        }
        return
    }
    if ($wasPayload) {
        $script:lastHealthProbeFailedPayload = $true
        Write-DaemonLog "WARNING: 36KB payload health check failed (possible TSPU cutoff)"
    } else {
        $script:lastHealthProbeFailedPayload = $false
    }

    $script:healthFailCount++
    if ($script:healthFailCount -eq 1) {
        $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - $script:healthRetryIntervalSec))
        $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - $script:healthRetryIntervalSec)
        return
    }

    if ($script:healthFailCount -ge 2) {
        $script:lastProbeRttMs = -1
        $script:lastHealthProbeFailedPayload = $false
        $cooldownSec = if ($script:failoverStreak -eq 0) { 6 } elseif ($script:failoverStreak -eq 1) { 10 } elseif ($script:failoverStreak -eq 2) { 20 } else { 30 }
        if (($nowMono - $script:lastXrayStartedMono) -lt [double]$cooldownSec) {
            $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 2))
            $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 2)
            return
        }
        if (Test-VpnServerReachable) {
            $failedProf = Get-ActiveProfile
            if ($null -ne $failedProf) {
                Mark-ProfileFailed $failedProf.id
            }
            $found = Select-WorkingProfile "health probe failed $($script:healthFailCount)x (streak=$($script:failoverStreak))" $true $false
            $script:healthFailCount = 0
            if ($found) {
                $script:failoverStreak = 0
                Start-Xray $true -ForceHy2Restart | Out-Null
                if ([bool]$script:state.full_vpn) {
                    Sync-SingBoxAndNrpt
                } else {
                    Flush-SystemDnsCache
                }
            } else {
                $script:failoverStreak++
                $nextRetrySec = [Math]::Min(30, 8 * $script:failoverStreak)
                $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - $nextRetrySec))
                $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - $nextRetrySec)
            }
        } else {
            Write-DaemonLog "Health probe failed $($script:healthFailCount)x and VPN server is unreachable (Wi-Fi offline); waiting for network."
            $script:healthFailCount = 0
        }
    }
}

function Enforce-DiscordTunClean {
    $isFull = [bool]$script:state.full_vpn
    $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
    if ($iface) {
        $dns = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $hasDns = ($null -ne $dns -and $null -ne $dns.ServerAddresses -and $dns.ServerAddresses.Count -gt 0)
        if ($isFull) {
            if ($iface.InterfaceMetric -ne 5) {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 5 -ErrorAction SilentlyContinue
            }
            $hasFullDns = ($hasDns -and ($dns.ServerAddresses -contains "172.20.0.2") -and $dns.ServerAddresses.Count -eq 1)
            if (-not $hasFullDns) {
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ServerAddresses "172.20.0.2" -ErrorAction SilentlyContinue
            }
        } else {
            if ($iface.InterfaceMetric -ne 500) {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 500 -ErrorAction SilentlyContinue
            }
            if ($hasDns) {
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ResetServerAddresses -ErrorAction SilentlyContinue
            }
        }
    }
    $iface6 = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -ErrorAction SilentlyContinue
    if ($iface6) {
        $dns6 = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -ErrorAction SilentlyContinue
        $hasDns6 = ($null -ne $dns6 -and $null -ne $dns6.ServerAddresses -and $dns6.ServerAddresses.Count -gt 0)
        $targetMet6 = if ($isFull) { 5 } else { 500 }
        if ($iface6.InterfaceMetric -ne $targetMet6) {
            Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -InterfaceMetric $targetMet6 -ErrorAction SilentlyContinue
        }
        if ($hasDns6) {
            Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ResetServerAddresses -ErrorAction SilentlyContinue
        }
    }
}

function Configure-DiscordTun {
    $isFull = [bool]$script:state.full_vpn
    $deadlineMono = (Get-MonoSec) + 15.0
    $configured = $false
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ($null -eq $script:sbProc -or $script:sbProc.HasExited) {
            $ec = if ($script:sbProc) { $script:sbProc.ExitCode } else { "null" }
            Write-DaemonLog "WARNING: sing-box.exe exited (code=$ec) while waiting for unitymesh-discord."
            return $false
        }
        $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        if ($iface) {
            if ($isFull) {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 5 -ErrorAction SilentlyContinue
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -InterfaceMetric 5 -ErrorAction SilentlyContinue
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ServerAddresses "172.20.0.2" -ErrorAction SilentlyContinue
            } else {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 500 -ErrorAction SilentlyContinue
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -InterfaceMetric 500 -ErrorAction SilentlyContinue
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ResetServerAddresses -ErrorAction SilentlyContinue
            }
            $configured = $true
            break
        }
        Start-Sleep -Milliseconds 50
    }
    if ($configured) {
        Start-Sleep -Milliseconds 150
        Enforce-DiscordTunClean
        Start-Sleep -Milliseconds 250
        Enforce-DiscordTunClean
        $checkIf = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $checkDns = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $dnsList = if ($checkDns -and $checkDns.ServerAddresses) { $checkDns.ServerAddresses -join "," } else { "(none)" }
        Write-DaemonLog "Configured unitymesh-discord: Metric=$($checkIf.InterfaceMetric), DNS=$dnsList"
        return $true
    } else {
        Write-DaemonLog "WARNING: unitymesh-discord interface did not appear within 15s"
        return $false
    }
}

function Start-SingBox($plan) {
    Stop-SingBox
    Rotate-LogFile "$logDir\sing-box.log" 2097152
    Rotate-LogFile "$logDir\sing-box.err.log" 2097152
    $cfgToUse = Prepare-SingBoxRuntimeConfig $plan
    if ([string]::IsNullOrWhiteSpace($cfgToUse)) {
        Set-DaemonError "singbox_config_failed" "Не удалось собрать конфиг sing-box"
        return $false
    }
    $p = $null
    try {
        $p = Start-Process -FilePath $sbExe `
            -ArgumentList @("run", "-c", $cfgToUse) `
            -WorkingDirectory $binDir `
            -WindowStyle Hidden `
            -RedirectStandardOutput "$logDir\sing-box.log" `
            -RedirectStandardError "$logDir\sing-box.err.log" `
            -PassThru
    } catch {
        Write-DaemonLog "ERROR: Failed to launch sing-box.exe: $_"
        $p = $null
    }
    if ($null -eq $p) {
        Set-DaemonError "singbox_launch_failed" "Не удалось запустить sing-box.exe"
        return $false
    }
    try { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal } catch {}
    $script:sbProc = $p
    Write-DaemonLog "Started sing-box.exe PID=$($p.Id)"
    $tunOk = Configure-DiscordTun
    Refresh-NetCache -Force
    if (-not $tunOk -or $null -eq $script:sbProc -or $script:sbProc.HasExited) {
        Write-DaemonLog "ERROR: sing-box.exe failed to bring up unitymesh-discord; cleaning up."
        Stop-SingBox
        Set-DaemonError "singbox_tun_failed" "Туннель unitymesh-discord не поднялся"
        return $false
    }
    $script:sbFailStreak = 0
    $script:sbNextRetryMono = 0.0
    $script:lastTunCleanMono = Get-MonoSec
    Publish-StatusSnapshot
    return $true
}

function Stop-SingBox {
    if ($script:sbProc) {
        try {
            if (-not $script:sbProc.HasExited) {
                Write-DaemonLog "Stopping sing-box.exe PID=$($script:sbProc.Id)"
                Stop-Process -Id $script:sbProc.Id -Force -ErrorAction SilentlyContinue
                try { $script:sbProc.WaitForExit(3000) | Out-Null } catch {}
            }
        } catch {}
        try { $script:sbProc.Dispose() } catch {}
    }
    try {
        Get-CimInstance Win32_Process -Filter "Name='sing-box.exe'" -ErrorAction SilentlyContinue | Where-Object {
            $_.ExecutablePath -eq $sbExe -and $_.CommandLine -and ($_.CommandLine -match 'sing-box(\.runtime)?\.json')
        } | ForEach-Object {
            Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
        }
    } catch {}
    $script:sbProc = $null
    $deadlineMono = (Get-MonoSec) + 3.0
    while ((Get-MonoSec) -lt $deadlineMono) {
        $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        if (-not $iface) { break }
        Start-Sleep -Milliseconds 100
    }
    $script:cachedTunUp = $false
    $script:cachedTunMet = 0
}

function Sync-SingBoxAndNrpt {
    if (-not $script:vpnEnabled) {
        Stop-SingBox
        Remove-DiscordNrpt
        return
    }
    $null = Get-ExternalNrptNamespaces -Force
    $plan = Get-ActiveTunPlan
    if ($plan.need_singbox) {
        $sbStarted = Start-SingBox $plan
        if ($sbStarted) {
            if ($plan.full_vpn) {
                Add-DiscordNrpt @() -GlobalRoot
            } else {
                Add-DiscordNrpt $plan.domains
            }
        } else {
            Remove-DiscordNrpt
        }
    } else {
        Stop-SingBox
        Remove-DiscordNrpt
    }
    ipconfig /flushdns | Out-Null
    Refresh-NetCache -Force
}

function Stop-Xray {
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        if ([UnityMeshAppProxyShield]::IsVpnActive) {
            [UnityMeshAppProxyShield]::BeginRecovery()
        }
    } catch {}
    if ($script:xrayProc) {
        try {
            if (-not $script:xrayProc.HasExited) {
                Write-DaemonLog "Stopping xray.exe PID=$($script:xrayProc.Id)"
                Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
                try { [void]$script:xrayProc.WaitForExit(1500) } catch {}
            }
        } catch {}
        try { $script:xrayProc.Dispose() } catch {}
    }
    Stop-ByExactPath $xrayExe
    Stop-Hy2Relay
    $script:xrayProc = $null
    $script:xrayMode = "stopped"
    $deadlineMono = (Get-MonoSec) + 1.5
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ((-not (Test-PortListening 10894)) -and (-not (Test-PortListening 20808)) -and (-not (Test-PortListening 20812))) { break }
        Start-Sleep -Milliseconds 30
    }
}

function Enable-Vpn {
    $script:vpnStarting = $true
    try {
        $allSubNodes = @(Get-AllSubscriptionNodes)
        if ($allSubNodes.Count -eq 0) {
            Write-DaemonLog "WARNING: Enable-Vpn skipped because no subscription servers are configured."
            $script:vpnEnabled = $false
            try {
                [UnityMeshHttpProxyShield]::SetVpnActive($false)
                [UnityMeshAppProxyShield]::SetVpnActive($false)
            } catch {}
            Set-DaemonError "no_subscription_nodes" "Добавьте подписку VPN в Настройки -> Подписки"
            return
        }
        Sync-AppProxyShieldPorts
        try {
            [UnityMeshHttpProxyShield]::SetVpnActive($true)
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::SetVpnActive($true)
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        Reset-HealthProbe
        $script:healthFailCount = 0
        $script:failoverStreak = 0
        $script:highRttStreak = 0
        $script:sbFailStreak = 0
        $script:sbNextRetryMono = 0.0
        $script:wakeRecoveryPending = $false
        $null = Get-ExternalNrptNamespaces -Force
        $plan = Get-ActiveTunPlan
        Write-DaemonLog "Enable-Vpn requested (discord=$($plan.discord_on), full_vpn=$($plan.full_vpn), domains=$($plan.domains.Count))"
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        Clear-AllProfilePenalties
        $null = Select-WorkingProfile "vpn enable" $false
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        $xrProc = Start-Xray $true
        if ($null -eq $xrProc) {
            Write-DaemonLog "ERROR: Enable-Vpn failed to start xray.exe; aborting."
            $script:vpnEnabled = $false
            try {
                [UnityMeshHttpProxyShield]::SetVpnActive($false)
                [UnityMeshAppProxyShield]::SetVpnActive($false)
            } catch {}
            if ([string]::IsNullOrEmpty($script:lastErrorCode)) {
                Set-DaemonError "xray_start_failed" "Не удалось запустить ядро xray"
            }
            return
        }
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        if ($plan.need_singbox) {
            $sbStarted = Start-SingBox $plan
            if ($sbStarted) {
                if ($plan.full_vpn) {
                    Add-DiscordNrpt @() -GlobalRoot
                } else {
                    Add-DiscordNrpt $plan.domains
                }
            } else {
                Remove-DiscordNrpt
            }
        } else {
            Stop-SingBox
            Remove-DiscordNrpt
        }
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        Apply-AllEnabledProxyHooks
        Flush-SystemDnsCache
        $script:vpnEnabled = $true
        $script:connectedAt = Get-Date
        Refresh-NetCache -Force
        $fp = Get-NetFingerprint
        $script:lastHasNet = $fp.has_net
        $script:lastNetFingerprint = $fp.fingerprint
        Clear-DaemonError
        Publish-StatusSnapshot
        Write-DaemonLog "Enable-Vpn complete."
    } finally {
        $script:vpnStarting = $false
    }
}

function Disable-Vpn([switch]$CleanupHooks) {
    Write-DaemonLog "Disable-Vpn requested (cleanupHooks=$CleanupHooks)"
    $script:vpnEnabled = $false
    $script:vpnStarting = $false
    $script:cachedSocksOk = $false
    $script:wakeRecoveryPending = $false
    $script:connectedAt = $null
    $script:lastProbeRttMs = -1
    try {
        [UnityMeshHttpProxyShield]::SetVpnActive($false)
        [UnityMeshAppProxyShield]::SetVpnActive($false)
    } catch {}
    Reset-HealthProbe
    $script:healthFailCount = 0
    $script:failoverStreak = 0
    $script:highRttStreak = 0
    Stop-SingBox
    Stop-Xray
    Remove-DiscordNrpt
    if ($CleanupHooks) {
        Suspend-AllProxyHooks
    } else {
        Sync-AppProxyShieldPorts
    }
    Flush-SystemDnsCache
    Refresh-NetCache -Force
    Clear-DaemonError
    Publish-StatusSnapshot
    $remSb = @([System.Diagnostics.Process]::GetProcessesByName("sing-box"))
    $remXr = @([System.Diagnostics.Process]::GetProcessesByName("xray"))
    foreach ($rx in $remXr) { try { $rx.Dispose() } catch {} }
    foreach ($rs in $remSb) { try { $rs.Dispose() } catch {} }
    Write-DaemonLog "Disable-Vpn complete (remaining sing-box=$($remSb.Count), xray=$($remXr.Count))."
}

$script:wakeRecoveryPending     = $false
$script:wakeRecoveryReason      = ""
$script:wakeRecoveryStartedAt   = [DateTime]::MinValue
$script:wakeRecoveryStartedMono = 0.0
$script:wakeRecoveryDeadlineMono = 0.0
$script:wakeRecoveryLastCheckMono = -10000.0

function Step-WakeRecovery {
    if (-not $script:wakeRecoveryPending) { return }
    if (-not $script:vpnEnabled) {
        $script:wakeRecoveryPending = $false
        return
    }
    $nowMono = Get-MonoSec
    if (($nowMono - $script:wakeRecoveryLastCheckMono) -lt 0.25) {
        return
    }
    $script:wakeRecoveryLastCheckMono = $nowMono

    $wakeFp = Get-NetFingerprint
    if ($wakeFp.has_net -and (Test-VpnServerReachable)) {
        $fpChanged = ($wakeFp.fingerprint -ne $script:lastNetFingerprint)
        $script:wakeRecoveryPending = $false
        $script:lastHasNet = $wakeFp.has_net
        $script:lastNetFingerprint = $wakeFp.fingerprint
        Refresh-NetCache -Force
        try {
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        if ($fpChanged) {
            $null = Select-WorkingProfile "wake network changed" $false
        }
        $plan = Get-ActiveTunPlan
        $actProf = Get-ActiveProfile
        Start-Xray $true -ForceHy2Restart | Out-Null
        $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 3))
        $script:lastHealthProbeMono = (Get-MonoSec) - [double]($script:healthIntervalSec - 3)
        if ($plan.need_singbox) {
            if ($plan.full_vpn -or -not $script:cachedTunUp -or $null -eq $script:sbProc -or $script:sbProc.HasExited -or ($script:cachedLocalDns -and $script:cachedLocalDns -ne $script:activeSingBoxLocalDns)) {
                Sync-SingBoxAndNrpt
            } else {
                Enforce-DiscordTunClean
                Flush-SystemDnsCache
            }
        } else {
            Flush-SystemDnsCache
        }
        $actProfLabel = if ($actProf) { [string]$actProf.id } else { "none" }
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        try { [UnityMeshNetWatcher]::ConsumeNetChange(0) | Out-Null } catch {}
        $elMs = [int][Math]::Max(1, [Math]::Round(((Get-MonoSec) - $script:wakeRecoveryStartedMono) * 1000.0))
        Write-DaemonLog "Wake recovery complete in ${elMs}ms on profile $actProfLabel ($($script:wakeRecoveryReason))"
        return
    }

    if ($nowMono -ge $script:wakeRecoveryDeadlineMono) {
        $script:wakeRecoveryPending = $false
        $script:lastHasNet = $false
        $script:lastNetFingerprint = ""
        $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 5))
        $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 5)
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        Write-DaemonLog "Wake: Wi-Fi/VPN server not reachable yet after 25s; waiting for network return."
    }
}

function Invoke-WakeRecovery([string]$reason) {
    $nowMono = Get-MonoSec
    $shieldStalled = ($script:vpnEnabled -and ((-not [UnityMeshHttpProxyShield]::IsBackendReady) -or (-not [UnityMeshAppProxyShield]::IsBackendReady)))
    if ($script:wakeRecoveryPending -or ((-not $shieldStalled) -and (($nowMono - $script:lastWakeMono) -lt 4.0))) {
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        return
    }
    $script:lastWakeAt = Get-Date
    $script:lastWakeMono = $nowMono
    if (-not $script:vpnEnabled) {
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        try { [UnityMeshNetWatcher]::ConsumeNetChange(0) | Out-Null } catch {}
        return
    }
    Write-DaemonLog "Wake/resume recovery ($reason)..."
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        [UnityMeshAppProxyShield]::BeginRecovery()
    } catch {}
    Reset-HealthProbe
    Clear-AllProfilePenalties
    $script:healthFailCount = 0
    $script:failoverStreak = 0
    $script:highRttStreak = 0
    try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
    try { [UnityMeshNetWatcher]::ConsumeNetChange(0) | Out-Null } catch {}

    $script:wakeRecoveryReason       = $reason
    $script:wakeRecoveryStartedAt    = Get-Date
    $script:wakeRecoveryStartedMono  = $nowMono
    $script:wakeRecoveryDeadlineMono = $nowMono + 25.0
    $script:wakeRecoveryLastCheckMono = -10000.0
    $script:wakeRecoveryPending      = $true
    Step-WakeRecovery
}

function Invoke-NetChangeRecovery([string]$reason, $fp) {
    Refresh-NetCache -Force
    $plan = Get-ActiveTunPlan
    if ($script:vpnEnabled -and $fp.has_net) {
        Write-DaemonLog "Network change recovery ($reason): $($script:lastNetFingerprint) -> $($fp.fingerprint)"
        try {
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        Reset-HealthProbe
        Clear-AllProfilePenalties
        $script:healthFailCount = 0
        $script:failoverStreak = 0
        $script:highRttStreak = 0
        $found = Select-WorkingProfile $reason $false
        Start-Xray $true -ForceHy2Restart | Out-Null
        if (-not $found) {
            $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 3))
            $script:lastHealthProbeMono = (Get-MonoSec) - [double]($script:healthIntervalSec - 3)
        }
        if ($plan.need_singbox) {
            if ($plan.full_vpn -or -not $script:cachedTunUp -or $null -eq $script:sbProc -or $script:sbProc.HasExited -or ($script:cachedLocalDns -and $script:cachedLocalDns -ne $script:activeSingBoxLocalDns)) {
                Sync-SingBoxAndNrpt
            } else {
                Enforce-DiscordTunClean
                Flush-SystemDnsCache
            }
        } else {
            Flush-SystemDnsCache
        }
    }
}

function Start-GeodataAutoUpdateIfDue([switch]$Force) {
    if (-not $script:vpnEnabled) { return }
    $nowMono = Get-MonoSec
    if (-not $Force) {
        if (-not $script:lastHasNet -or $null -eq $script:connectedAt) { return }
        if (((Get-Date) - $script:connectedAt).TotalSeconds -lt 300) { return }
        if (($nowMono - $script:lastWakeMono) -lt 300.0) { return }
    }
    if ($null -ne $script:geodataWorkerProc -and (-not $script:geodataWorkerProc.HasExited)) { return }

    $due = $true
    if (-not $Force -and (Test-Path -LiteralPath $script:geodataLastCheckPath)) {
        try {
            $rawTs = ([System.IO.File]::ReadAllText($script:geodataLastCheckPath, $utf8NoBom)).Trim()
            [DateTime]$lastDt = [DateTime]::MinValue
            if ([DateTime]::TryParse($rawTs, [System.Globalization.CultureInfo]::InvariantCulture, [System.Globalization.DateTimeStyles]::RoundtripKind, [ref]$lastDt)) {
                if (([DateTime]::UtcNow - $lastDt.ToUniversalTime()).TotalDays -lt $script:geodataIntervalDays) {
                    $due = $false
                }
            }
        } catch {}
    }
    if (-not $due) { return }
    if ($Force) { $script:geodataManualPending = $true }

    $workerBody = @'
$ErrorActionPreference = 'Stop'
$base      = '__BASE__'
$binDir    = '__BINDIR__'
$logDir    = '__LOGDIR__'
$lastPath  = '__LASTPATH__'
$resPath   = '__RESPATH__'
$readyDir  = '__READYDIR__'
$stageDir  = Join-Path $logDir 'geodata-stage'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

try {
    if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

    $baseUrl = 'https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download'
    $changedNames = New-Object System.Collections.Generic.List[string]
    $expectedHashes = @{}
    $checkedCount = 0

    foreach ($name in @('geosite.dat', 'geoip.dat')) {
        $sumText = & curl.exe -fsSL -x http://127.0.0.1:10813 --connect-timeout 15 --max-time 20 ($baseUrl + '/' + $name + '.sha256sum') 2>$null
        if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($sumText)) { continue }
        $firstTok = ((@($sumText) -join ' ').Trim() -split '\s+')[0].Trim().ToLowerInvariant()
        if ($firstTok -notmatch '^[0-9a-f]{64}$') { continue }
        $checkedCount++

        $localFile = Join-Path $binDir $name
        $localHash = ''
        if (Test-Path -LiteralPath $localFile) {
            $localHash = (Get-FileHash -LiteralPath $localFile -Algorithm SHA256).Hash.ToLowerInvariant()
        }
        if ($localHash -ne $firstTok) {
            $expectedHashes[$name] = $firstTok
            $changedNames.Add($name)
        }
    }

    if ($checkedCount -eq 0) {
        throw "Failed to fetch geodata checksums"
    }

    if ($changedNames.Count -eq 0) {
        if ($checkedCount -ge 2) {
            [System.IO.File]::WriteAllText($lastPath, ([DateTime]::UtcNow.ToString('o')), $utf8NoBom)
        }
        [System.IO.File]::WriteAllText($resPath, 'up_to_date', $utf8NoBom)
        Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
        exit 0
    }

    foreach ($name in $changedNames) {
        $dst = Join-Path $stageDir $name
        & curl.exe -fsSL -x http://127.0.0.1:10813 --connect-timeout 15 --max-time 60 ($baseUrl + '/' + $name) -o $dst 2>$null
        if ($LASTEXITCODE -ne 0 -or (-not (Test-Path -LiteralPath $dst))) { throw "Download failed for $name" }
        if ((Get-Item -LiteralPath $dst).Length -lt 500000) { throw "Downloaded $name too small" }
        $gotHash = (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($gotHash -ne $expectedHashes[$name]) { throw "SHA256 mismatch for $name" }
    }

    foreach ($name in @('geosite.dat', 'geoip.dat')) {
        $stageFile = Join-Path $stageDir $name
        if (-not (Test-Path -LiteralPath $stageFile)) {
            $curFile = Join-Path $binDir $name
            if (Test-Path -LiteralPath $curFile) {
                Copy-Item -LiteralPath $curFile -Destination $stageFile -Force
            }
        }
    }

    $testCfg = Join-Path $base 'xray.runtime.json'
    if (-not (Test-Path -LiteralPath $testCfg)) { $testCfg = Join-Path $base 'xray-direct.json' }
    if (Test-Path -LiteralPath $testCfg) {
        $prevAsset = $env:XRAY_LOCATION_ASSET
        $env:XRAY_LOCATION_ASSET = $stageDir
        & (Join-Path $binDir 'xray.exe') run -test -c $testCfg *> $null
        $rc = $LASTEXITCODE
        $env:XRAY_LOCATION_ASSET = $prevAsset
        if ($rc -ne 0) { throw "xray -test failed with code $rc" }
    }

    if (Test-Path -LiteralPath $readyDir) { Remove-Item -LiteralPath $readyDir -Recurse -Force -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $readyDir | Out-Null
    foreach ($name in $changedNames) {
        Move-Item -LiteralPath (Join-Path $stageDir $name) -Destination (Join-Path $readyDir $name) -Force
    }
    [System.IO.File]::WriteAllText((Join-Path $readyDir 'ready.flag'), ($changedNames -join ','), $utf8NoBom)
    if ($checkedCount -ge 2) {
        [System.IO.File]::WriteAllText($lastPath, ([DateTime]::UtcNow.ToString('o')), $utf8NoBom)
    }
    [System.IO.File]::WriteAllText($resPath, ('updated:' + ($changedNames -join ',')), $utf8NoBom)
    Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
    exit 0
} catch {
    try { [System.IO.File]::WriteAllText($resPath, 'error', $utf8NoBom) } catch {}
    if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue }
    exit 1
}
'@
    $workerBody = $workerBody.Replace('__BASE__', $base).Replace('__BINDIR__', $binDir).Replace('__LOGDIR__', $logDir).Replace('__LASTPATH__', $script:geodataLastCheckPath).Replace('__RESPATH__', $script:geodataLastResultPath).Replace('__READYDIR__', $script:geodataReadyDir)
    try {
        if ($null -ne $script:geodataWorkerProc) {
            try { $script:geodataWorkerProc.Dispose() } catch {}
            $script:geodataWorkerProc = $null
        }
        [System.IO.File]::WriteAllText($script:geodataWorkerScript, $workerBody, [System.Text.Encoding]::UTF8)
        $script:geodataWorkerProc = Start-Process -FilePath "powershell.exe" `
            -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $script:geodataWorkerScript) `
            -WindowStyle Hidden `
            -PassThru
        if ($null -ne $script:geodataWorkerProc) {
            Write-DaemonLog "Started background geodata update check (PID=$($script:geodataWorkerProc.Id))."
        }
    } catch {
        Write-DaemonLog "WARNING: Failed to start geodata worker: $_"
    }
}

function Apply-PendingGeodataUpdate([switch]$Force) {
    $flagPath = Join-Path $script:geodataReadyDir "ready.flag"
    if ($null -ne $script:geodataWorkerProc -and $script:geodataWorkerProc.HasExited) {
        try { $script:geodataWorkerProc.Dispose() } catch {}
        $script:geodataWorkerProc = $null
        if (-not (Test-Path -LiteralPath $flagPath)) {
            $script:geodataManualPending = $false
        }
    }
    if (-not $script:vpnEnabled) { return }
    if (-not (Test-Path -LiteralPath $flagPath)) { return }
    $nowMono = Get-MonoSec
    $isImmediate = ($Force -or $script:geodataManualPending)
    if (-not $isImmediate) {
        if (($nowMono - $script:lastWakeMono) -lt 300.0 -or ($nowMono - $script:lastXrayStartedMono) -lt 120.0) { return }
    }
    $script:geodataManualPending = $false

    Write-DaemonLog "Applying validated geodata update..."
    $applied = @()
    $backups = @{}
    try {
        try {
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        if ($script:xrayProc -and -not $script:xrayProc.HasExited) {
            Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
            try { $script:xrayProc.WaitForExit(2000) | Out-Null } catch {}
        }
        Stop-ByExactPath $xrayExe
        $stopDeadlineMono = (Get-MonoSec) + 3.0
        while ((Get-MonoSec) -lt $stopDeadlineMono) {
            $stillXray = @([System.Diagnostics.Process]::GetProcessesByName("xray"))
            $stillCnt = $stillXray.Count
            foreach ($sx in $stillXray) { try { $sx.Dispose() } catch {} }
            if ($stillCnt -eq 0 -and (-not (Test-PortListening 10894)) -and (-not (Test-PortListening 20808)) -and (-not (Test-PortListening 20812))) { break }
            Start-Sleep -Milliseconds 100
        }

        foreach ($name in @("geosite.dat", "geoip.dat")) {
            $readyFile = Join-Path $script:geodataReadyDir $name
            if (Test-Path -LiteralPath $readyFile) {
                $dstFile = Join-Path $binDir $name
                $bakFile = "$dstFile.bak"
                if (Test-Path -LiteralPath $dstFile) {
                    Copy-Item -LiteralPath $dstFile -Destination $bakFile -Force -ErrorAction Stop
                    $backups[$dstFile] = $bakFile
                }
                Copy-Item -LiteralPath $readyFile -Destination $dstFile -Force -ErrorAction Stop
                $applied += $name
            }
        }
        foreach ($bak in $backups.Values) {
            if (Test-Path -LiteralPath $bak) { Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue }
        }
        Write-DaemonLog ("Geodata updated successfully: " + ($applied -join ", "))
    } catch {
        Write-DaemonLog "ERROR applying geodata update, rolling back: $_"
        foreach ($dstFile in $backups.Keys) {
            $bak = $backups[$dstFile]
            if (Test-Path -LiteralPath $bak) {
                try { Copy-Item -LiteralPath $bak -Destination $dstFile -Force -ErrorAction SilentlyContinue } catch {}
                try { Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue } catch {}
            }
        }
    } finally {
        if (Test-Path -LiteralPath $script:geodataReadyDir) {
            Remove-Item -LiteralPath $script:geodataReadyDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        if ($script:vpnEnabled) {
            Start-Xray $true | Out-Null
        }
        Flush-SystemDnsCache
    }
}


function Invoke-SelfHeal([switch]$FullRepair) {
    foreach ($reqBin in @($xrayExe, $sbExe)) {
        if (-not (Test-Path -LiteralPath $reqBin)) {
            Write-DaemonLog "WARNING (self-heal): missing core file $reqBin"
        }
    }

    if ([string]::IsNullOrWhiteSpace($script:authToken) -or -not (Test-Path -LiteralPath $tokenPath)) {
        try {
            $rngBytes = New-Object byte[] 24
            $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
            $rng.GetBytes($rngBytes)
            $rng.Dispose()
            $newTok = (($rngBytes | ForEach-Object { $_.ToString("x2") }) -join "")
            [System.IO.File]::WriteAllText($tokenPath, $newTok, $utf8NoBom)
            & icacls.exe $tokenPath /inheritance:r /grant:r "*S-1-5-18:(F)" /grant:r "*S-1-5-32-544:(F)" /grant:r "*S-1-5-32-545:(R)" | Out-Null
            $script:authToken = $newTok
            Write-DaemonLog "Self-heal: regenerated missing auth.token"
        } catch {
            Write-DaemonLog "WARNING (self-heal): failed regenerating auth.token: $_"
        }
    }

    Get-ChildItem -LiteralPath $logDir -Filter "probe*.json" -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $probeDir) {
        Get-ChildItem -LiteralPath $probeDir -Filter "probe*.json" -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
    }
    if (-not $FullRepair) {
        Remove-DiscordNrpt
        return
    }

    Write-DaemonLog "Self-heal FULL REPAIR requested..."
    $wasEnabled = [bool]$script:vpnEnabled
    Reset-HealthProbe
    $script:healthFailCount = 0
    $script:failoverStreak = 0
    $script:highRttStreak = 0
    $script:socksDeadStreak = 0
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        [UnityMeshAppProxyShield]::BeginRecovery()
    } catch {}
    Stop-UnityMeshProcesses
    Remove-DiscordNrpt
    $null = Sync-SystemClockIfSkewed
    if ($wasEnabled) {
        Enable-Vpn
    } else {
        Disable-Vpn
    }
    Write-DaemonLog "Self-heal FULL REPAIR finished."
}
