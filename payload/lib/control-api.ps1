$script:cachedSocksOk = $false
$script:lastStatusPubMono = -10000.0
$script:lastErrorCode = ""
$script:lastErrorDetail = ""

function Set-DaemonError([string]$code, [string]$detail) {
    $cleanCode = if ([string]::IsNullOrWhiteSpace($code)) { "" } else { ($code -replace '[\r\n\t]+', ' ').Trim() }
    $cleanDetail = if ([string]::IsNullOrWhiteSpace($detail)) { "" } else { ($detail -replace '[\r\n\t]+', ' ').Trim() }
    if ($cleanDetail.Length -gt 240) {
        $cleanDetail = $cleanDetail.Substring(0, 240) + "..."
    }
    $script:lastErrorCode = $cleanCode
    $script:lastErrorDetail = $cleanDetail
    Publish-StatusSnapshot
}

function Clear-DaemonError {
    if ((-not [string]::IsNullOrEmpty($script:lastErrorCode)) -or (-not [string]::IsNullOrEmpty($script:lastErrorDetail))) {
        $script:lastErrorCode = ""
        $script:lastErrorDetail = ""
        Publish-StatusSnapshot
    }
}

function Get-StatusJson([switch]$UseCachedSocks) {
    $xrayRunning = ($null -ne $script:xrayProc -and -not $script:xrayProc.HasExited)
    $modeStr = if ($xrayRunning) { $script:xrayMode } else { "stopped" }
    $sbRunning = ($null -ne $script:sbProc -and -not $script:sbProc.HasExited)
    if ($UseCachedSocks) {
        $socksOk = ($xrayRunning -and [bool]$script:cachedSocksOk)
    } else {
        $socksOk = ($xrayRunning -and (Test-SocksListening))
        $script:cachedSocksOk = $socksOk
    }

    $uptimeSec = 0
    if ($script:vpnEnabled -and $null -ne $script:connectedAt) {
        $uptimeSec = [int][Math]::Max(0, ((Get-Date) - $script:connectedAt).TotalSeconds)
    }

    $disc = Get-AppById "discord"
    $discEnabled = ($null -ne $disc -and [bool]$disc.enabled)
    $prof = Get-ActiveProfile
    $allSubNodes = @(Get-AllSubscriptionNodes)

    $prefProf = if ([string]::IsNullOrWhiteSpace([string]$script:state.preferred_profile)) { "auto" } else { [string]$script:state.preferred_profile }
    $latMs = if ($script:vpnEnabled) { [int]$script:lastProbeRttMs } else { -1 }
    $custDirectArr = if ($script:state.custom_direct_domains) { [string[]]@($script:state.custom_direct_domains) } else { [string[]]@() }
    $custProxyArr = if ($script:state.custom_proxy_domains) { [string[]]@($script:state.custom_proxy_domains) } else { [string[]]@() }
    $actProfId = if ($null -ne $prof) { [string]$prof.id } else { "" }
    $actProfLabel = if ($null -ne $prof) { [string]$prof.label } else { "" }
    $actProfPort = if ($null -ne $prof) { [int]$prof.port } else { 0 }
    $srvHost = if ($prof -and $prof.host) {
        [string]$prof.host
    } elseif ($script:vpnServerHost) {
        [string]$script:vpnServerHost
    } else {
        ""
    }
    $subsCnt = [int]$script:subscriptions.Count
    $totalNodesCnt = [int]$allSubNodes.Count
    $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
    return ('{{"vpn_enabled":{0},"discord_tun_enabled":{1},"autostart_vpn":{2},"bypass_ru":{3},"full_vpn":{24},"xray_running":{4},"xray_mode":"{5}","singbox_running":{6},"socks_listening":{7},"tun_up":{8},"tun_metric":{9},"default_route_iface":"{10}","nrpt_active":{11},"uptime_sec":{12},"active_profile":"{13}","active_profile_label":"{14}","active_port":{15},"preferred_profile":"{16}","latency_ms":{17},"custom_direct_domains":{18},"custom_proxy_domains":{19},"apps":{20},"server_host":"{21}","starting":{22},"subscriptions_count":{23},"total_nodes":{25},"last_error_code":"{26}","last_error_detail":"{27}"}}' -f `
        (& $b $script:vpnEnabled),
        (& $b $discEnabled),
        (& $b $script:state.autostart_vpn),
        (& $b ([bool]$script:state.bypass_ru)),
        (& $b $xrayRunning),
        (Escape-JsonAscii $modeStr),
        (& $b $sbRunning),
        (& $b $socksOk),
        (& $b $script:cachedTunUp),
        $script:cachedTunMet,
        (Escape-JsonAscii $script:cachedDefIface),
        (& $b $script:cachedNrpt),
        $uptimeSec,
        (Escape-JsonAscii $actProfId),
        (Escape-JsonAscii $actProfLabel),
        $actProfPort,
        (Escape-JsonAscii $prefProf),
        $latMs,
        (Format-JsonStringArray $custDirectArr),
        (Format-JsonStringArray $custProxyArr),
        (Format-AppsJson $script:state.apps),
        (Escape-JsonAscii $srvHost),
        (& $b $script:vpnStarting),
        $subsCnt,
        (& $b ([bool]$script:state.full_vpn)),
        $totalNodesCnt,
        (Escape-JsonAscii ([string]$script:lastErrorCode)),
        (Escape-JsonAscii ([string]$script:lastErrorDetail)))
}

function Publish-StatusSnapshot {
    try {
        $snapJson = Get-StatusJson -UseCachedSocks
        [UnityMeshControlHttpServer]::UpdateStatusSnapshot($snapJson)
        $script:lastStatusPubMono = Get-MonoSec
    } catch {}
}

function Send-HttpResponse($client, [int]$statusCode, [string]$statusText, [string]$jsonBody) {
    if ($null -eq $client) { return }
    try {
        [UnityMeshControlHttpServer]::SendJsonResponse($client, $statusCode, $statusText, $jsonBody)
    } catch {}
}

function Read-RawHttpRequest($stream) {
    $ms = New-Object System.IO.MemoryStream
    $buf = New-Object byte[] 4096
    $headerEnd = -1
    $ioSw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($ms.Length -lt 16384 -and $ioSw.ElapsedMilliseconds -lt 4000) {
        $n = $stream.Read($buf, 0, $buf.Length)
        if ($n -le 0) { break }
        $ms.Write($buf, 0, $n)
        $arr = $ms.ToArray()
        for ($i = 0; $i -le ($arr.Length - 4); $i++) {
            if ($arr[$i] -eq 13 -and $arr[$i+1] -eq 10 -and $arr[$i+2] -eq 13 -and $arr[$i+3] -eq 10) {
                $headerEnd = $i
                break
            }
        }
        if ($headerEnd -ge 0) { break }
    }
    if ($ms.Length -ge 16384 -and $headerEnd -lt 0) { return [ordered]@{ error_code = 413; error_text = "Payload Too Large"; error_msg = "headers_too_large" } }
    if ($headerEnd -lt 0) {
        if ($ms.Length -eq 0) { return $null }
        return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "malformed_http" }
    }

    $allBytes = $ms.ToArray()
    $headerText = [System.Text.Encoding]::ASCII.GetString($allBytes, 0, $headerEnd)
    $crlf = [System.Text.Encoding]::ASCII.GetString(@(13, 10))
    $lines = $headerText -split $crlf
    if ($lines.Length -eq 0) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "empty_request" } }

    $parts = $lines[0].Split(' ')
    if ($parts.Length -lt 2) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "malformed_request_line" } }
    $method = $parts[0].ToUpperInvariant()
    $rawPath = $parts[1]
    $qIdx = $rawPath.IndexOf('?')
    $path = if ($qIdx -ge 0) { $rawPath.Substring(0, $qIdx) } else { $rawPath }

    $headers = @{}
    for ($i = 1; $i -lt $lines.Length; $i++) {
        $line = $lines[$i]
        $colon = $line.IndexOf(':')
        if ($colon -gt 0) {
            $k = $line.Substring(0, $colon).Trim().ToLowerInvariant()
            $v = $line.Substring($colon + 1).Trim()
            $headers[$k] = $v
        }
    }

    if ($headers.ContainsKey("transfer-encoding") -and ($headers["transfer-encoding"].ToLowerInvariant() -match 'chunked')) {
        return [ordered]@{ error_code = 501; error_text = "Not Implemented"; error_msg = "chunked_unsupported" }
    }

    $contentLen = 0
    if ($headers.ContainsKey("content-length")) {
        if (-not [int]::TryParse($headers["content-length"], [ref]$contentLen)) {
            return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "invalid_content_length" }
        }
    }
    if ($contentLen -lt 0) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "invalid_content_length" } }
    if ($contentLen -gt 65536) { return [ordered]@{ error_code = 413; error_text = "Payload Too Large"; error_msg = "body_too_large" } }

    $bodyStart = $headerEnd + 4
    $bodyText = ""
    if ($contentLen -gt 0) {
        $bodyMs = New-Object System.IO.MemoryStream
        $already = $allBytes.Length - $bodyStart
        if ($already -gt 0) {
            $take = [Math]::Min($already, $contentLen)
            $bodyMs.Write($allBytes, $bodyStart, $take)
        }
        while ($bodyMs.Length -lt $contentLen -and $ioSw.ElapsedMilliseconds -lt 4000) {
            $rem = $contentLen - [int]$bodyMs.Length
            $n = $stream.Read($buf, 0, [Math]::Min($buf.Length, $rem))
            if ($n -le 0) { break }
            $bodyMs.Write($buf, 0, $n)
        }
        if ($bodyMs.Length -lt $contentLen) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "incomplete_body" } }
        $bodyText = [System.Text.Encoding]::UTF8.GetString($bodyMs.ToArray())
    }

    return [ordered]@{
        method  = $method
        path    = $path
        headers = $headers
        body    = $bodyText
    }
}

function Parse-JsonBody([string]$rawBody) {
    if ([string]::IsNullOrWhiteSpace($rawBody)) { return $null }
    try {
        return ($rawBody | ConvertFrom-Json)
    } catch {
        return $null
    }
}

function Test-AppNeedsTunSync($app) {
    if ($null -eq $app) { return $false }
    if ($app.id -in @("discord", "serein", "telegram", "spotify")) { return $true }
    $hasDomains = (-not [string]::IsNullOrWhiteSpace([string]$app.domains))
    $hasExtraCidrs = (-not [string]::IsNullOrWhiteSpace([string]$app.extra_cidrs))
    $appLeaf = if ($app.exe) { [System.IO.Path]::GetFileName(([string]$app.exe).Trim().Trim('"')).ToLowerInvariant() } else { "" }
    $isTunMode = ([string]$app.mode -in @("proxy_env", "chromium", "discord_tun", "serein_tun", "telegram_tun"))
    return ($hasDomains -or $hasExtraCidrs -or $isTunMode -or ($appLeaf -eq "antigravity.exe"))
}

function Get-TunPlanSignature($plan) {
    if ($null -eq $plan) { return "" }
    return "{0}|{1}|{2}|{3}|{4}|{5}|{6}|{7}" -f `
        ([bool]$plan.full_vpn),
        ([bool]$plan.discord_on),
        ([bool]$plan.serein_on),
        ([bool]$plan.spotify_on),
        ([bool]$plan.telegram_on),
        (@($plan.domains) -join ","),
        (@($plan.procs) -join ","),
        (@($plan.extra_cidrs) -join ",")
}

function Invoke-ControlRoute($client, [string]$method, [string]$path, [string]$bodyText) {
    $req = [ordered]@{
        method = $method
        path   = $path
        body   = $bodyText
    }
    $routeKey = "$($req.method) $($req.path)"
    if ($script:vpnStarting -and $routeKey -ne "GET /status" -and $routeKey -ne "POST /vpn/disable") {
        Send-HttpResponse $client 503 "Service Unavailable" '{"error":"starting"}'
        return
    }
    switch ($routeKey) {
            "GET /status" {
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /profiles/probe" {
                Send-HttpResponse $client 200 "OK" '{"results":{}}'
            }
            "POST /vpn/on" {
                Enable-Vpn
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /vpn/off" {
                Disable-Vpn
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /vpn/disable" {
                $script:daemonShutdownRequested = $true
                Disable-Vpn -CleanupHooks
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /vpn/reconnect" {
                Write-DaemonLog "Reconnect requested"
                if (-not $script:vpnEnabled) {
                    Enable-Vpn
                } else {
                    $script:vpnStarting = $true
                    try {
                        $script:failoverStreak = 0
                        $script:highRttStreak = 0
                        Reset-HealthProbe
                        $script:healthFailCount = 0
                        $found = Select-WorkingProfile "manual reconnect" $true $false
                        if (-not $found) {
                            $null = Select-WorkingProfile "manual reconnect fallback" $true $true
                        }
                        $plan = Get-ActiveTunPlan
                        Start-Xray $true -ForceHy2Restart | Out-Null
                        if ($plan.need_singbox) {
                            Refresh-NetCache -Force
                            $tunUp = ($null -ne (Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue))
                            $dnsChanged = ($script:cachedLocalDns -and $script:activeSingBoxLocalDns -and ($script:cachedLocalDns -ne $script:activeSingBoxLocalDns))
                            if ($plan.full_vpn -or -not $tunUp -or $null -eq $script:sbProc -or $script:sbProc.HasExited -or $dnsChanged) {
                                $sbOk = Start-SingBox $plan
                                if ($sbOk) {
                                    if ($plan.full_vpn) {
                                        Add-DiscordNrpt @() -GlobalRoot
                                    } else {
                                        Add-DiscordNrpt $plan.domains
                                    }
                                } else {
                                    Remove-DiscordNrpt
                                }
                            } else {
                                Enforce-DiscordTunClean
                                Flush-SystemDnsCache
                            }
                        } else {
                            Stop-SingBox
                            Remove-DiscordNrpt
                            Flush-SystemDnsCache
                        }
                        if ($null -eq $script:connectedAt) { $script:connectedAt = Get-Date }
                        Refresh-NetCache -Force
                        $fp = Get-NetFingerprint
                        $script:lastHasNet = $fp.has_net
                        $script:lastNetFingerprint = $fp.fingerprint
                    } finally {
                        $script:vpnStarting = $false
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/profile" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $reqProf = ([string]$payload.profile).Trim()
                $validProf = ($reqProf -eq "auto")
                if (-not $validProf -and $reqProf.StartsWith("sub_auto_")) {
                    $validProf = ($null -ne (Get-SubscriptionById $reqProf.Substring(9)))
                }
                if (-not $validProf) {
                    $validProf = ($null -ne (Get-ProfileById $reqProf))
                }
                if (-not $validProf) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_profile"}'
                    return
                }
                $autoConnectReq = ($null -ne $payload.auto_connect -and [bool]$payload.auto_connect)
                $script:state.preferred_profile = $reqProf
                if ($reqProf -eq "auto") {
                    Save-State
                    Write-DaemonLog "VPN profile mode -> auto (fresh race)"
                    if ($script:vpnEnabled) {
                        $null = Select-WorkingProfile "switched to auto (fresh race)" $false $false $true
                    } else {
                        $allFirst = @(Get-AllSubscriptionNodes)
                        if ($allFirst.Count -gt 0) {
                            $script:state.active_profile = [string]$allFirst[0].id
                            $script:vpnServerHost = [string]$allFirst[0].host
                        } else {
                            $script:state.active_profile = ""
                            $script:vpnServerHost = ""
                        }
                        Save-State
                    }
                } elseif ($reqProf.StartsWith("sub_auto_")) {
                    $subTargetId = $reqProf.Substring(9)
                    Clear-AllProfilePenalties
                    Save-State
                    Write-DaemonLog "VPN profile mode -> $reqProf"
                    if ($script:vpnEnabled) {
                        $okSub = Select-WorkingSubAutoProfile $subTargetId "switched to sub_auto" ""
                        if (-not $okSub) {
                            Write-DaemonLog "WARNING: Subscription auto-select ($subTargetId) found no working node on switch."
                            $subObjFb = Get-SubscriptionById $subTargetId
                            if ($subObjFb -and $subObjFb.nodes.Count -gt 0 -and (-not ([string]$script:state.active_profile).StartsWith("sub_" + $subTargetId + "_"))) {
                                $script:state.active_profile = [string]$subObjFb.nodes[0].id
                                $script:vpnServerHost = [string]$subObjFb.nodes[0].host
                                Save-State
                            }
                        }
                    } elseif (-not $autoConnectReq) {
                        $subObj = Get-SubscriptionById $subTargetId
                        if ($subObj -and $subObj.nodes.Count -gt 0) {
                            $script:state.active_profile = [string]$subObj.nodes[0].id
                            $script:vpnServerHost = [string]$subObj.nodes[0].host
                            Save-State
                        }
                    }
                } else {
                    Save-State
                    Write-DaemonLog "Pinned VPN profile -> $reqProf"
                    $pinnedTarget = Get-ProfileById $reqProf
                    if ($pinnedTarget) { $script:vpnServerHost = [string]$pinnedTarget.host }
                    else { $script:vpnServerHost = "" }
                    if ($script:vpnEnabled) {
                        $foundPin = Select-WorkingProfile "manual pin $reqProf" $false $true
                        if (-not $foundPin -and $script:state.active_profile -ne $reqProf) {
                            $script:state.active_profile = $reqProf
                            Save-State
                        }
                    } elseif (-not $autoConnectReq) {
                        $script:state.active_profile = $reqProf
                        Save-State
                    }
                }
                if ((-not $script:vpnEnabled) -and $autoConnectReq) {
                    Enable-Vpn
                } elseif ($script:vpnEnabled) {
                    Reset-HealthProbe
                    $script:healthFailCount = 0
                    $script:failoverStreak = 0
                    $script:highRttStreak = 0
                    Start-Xray $true | Out-Null
                    if ([bool]$script:state.full_vpn) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/reselect" {
                $payload = Parse-JsonBody $req.body
                $excludeCur = $true
                if ($null -ne $payload -and $null -ne $payload.exclude_current) {
                    $excludeCur = [bool]$payload.exclude_current
                }
                $allNodes = @(Get-AllSubscriptionNodes)
                if ($allNodes.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"no_subscription_nodes"}'
                    return
                }
                Clear-AllProfilePenalties
                $cur = Get-ActiveProfile
                $curId = if ($cur) { [string]$cur.id } else { "" }
                $pref = [string]$script:state.preferred_profile
                if (-not [string]::IsNullOrWhiteSpace($pref) -and $pref -ne "auto" -and (-not $pref.StartsWith("sub_auto_"))) {
                    $script:state.preferred_profile = "auto"
                    $pref = "auto"
                    Save-State
                }
                $exclId = if ($excludeCur -and $allNodes.Count -gt 1) { $curId } else { "" }
                $selected = $false
                if ($pref -and $pref.StartsWith("sub_auto_")) {
                    $subTargetId = $pref.Substring(9)
                    $subObj = Get-SubscriptionById $subTargetId
                    $subExcl = if ($excludeCur -and $subObj -and $subObj.nodes.Count -gt 1) { $curId } else { "" }
                    $selected = Select-WorkingSubAutoProfile $subTargetId "manual reselect" $subExcl
                    if (-not $selected -and (-not [string]::IsNullOrEmpty($subExcl))) {
                        $selected = Select-WorkingSubAutoProfile $subTargetId "manual reselect fallback" ""
                    }
                    if (-not $selected) {
                        $selected = Select-WorkingAllSubsAutoProfile "manual reselect sub fallback" $exclId
                    }
                } else {
                    $selected = Select-WorkingAllSubsAutoProfile "manual reselect" $exclId
                    if (-not $selected -and (-not [string]::IsNullOrEmpty($exclId))) {
                        $selected = Select-WorkingAllSubsAutoProfile "manual reselect fallback" ""
                    }
                }
                if ($script:vpnEnabled) {
                    Reset-HealthProbe
                    $script:healthFailCount = 0
                    $script:failoverStreak = 0
                    $script:highRttStreak = 0
                    if ($selected) {
                        Start-Xray $true | Out-Null
                        if ([bool]$script:state.full_vpn) {
                            Sync-SingBoxAndNrpt
                        } else {
                            Flush-SystemDnsCache
                        }
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/autostart_vpn/on" {
                $script:state.autostart_vpn = $true
                Save-State
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/autostart_vpn/off" {
                $script:state.autostart_vpn = $false
                Save-State
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/bypass_ru/on" {
                $script:state.bypass_ru = $true
                Save-State
                Write-DaemonLog "Bypass RU enabled"
                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    $bpPlan = Get-ActiveTunPlan
                    if ($bpPlan.need_singbox) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/bypass_ru/off" {
                $script:state.bypass_ru = $false
                Save-State
                Write-DaemonLog "Bypass RU disabled"
                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    $bpPlan = Get-ActiveTunPlan
                    if ($bpPlan.need_singbox) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/full_vpn/on" {
                $script:state.full_vpn = $true
                Save-State
                Write-DaemonLog "Full VPN mode enabled"
                Apply-AllEnabledProxyHooks
                if ($script:vpnEnabled) {
                    if (-not (Hot-UpdateXrayRouting)) {
                        Start-Xray $true | Out-Null
                    }
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/full_vpn/off" {
                $script:state.full_vpn = $false
                Save-State
                Write-DaemonLog "Full VPN mode disabled"
                Apply-AllEnabledProxyHooks
                if ($script:vpnEnabled) {
                    if (-not (Hot-UpdateXrayRouting)) {
                        Start-Xray $true | Out-Null
                    }
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/domains" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $directList = @(Parse-DomainInput $payload.direct)
                $rawProxyList = @(Parse-DomainInput $payload.proxy)
                $proxyList = @()
                foreach ($pd in $rawProxyList) {
                    if ($directList -notcontains $pd) {
                        $proxyList += $pd
                    }
                }
                $script:state.custom_direct_domains = $directList
                $script:state.custom_proxy_domains = $proxyList
                Save-State
                Sync-PacBypassDomains
                Write-DaemonLog "Updated custom domains: direct=$($directList.Count), proxy=$($proxyList.Count)"
                if ($script:vpnEnabled) {
                    if (-not (Hot-UpdateXrayRouting)) {
                        Start-Xray $true | Out-Null
                    }
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /domains/capture/start" {
                $off = [int64]0
                try {
                    if (Test-Path -LiteralPath $xrayAccessLog) {
                        $off = [int64](Get-Item -LiteralPath $xrayAccessLog -ErrorAction Stop).Length
                    }
                } catch {}
                $script:domCaptureStartOffset = $off
                $script:domCaptureStartedAt = Get-Date
                $script:domCaptureActive = $true
                Send-HttpResponse $client 200 "OK" '{"ok":true,"duration_sec":30}'
            }
            "GET /domains/capture" {
                Send-HttpResponse $client 200 "OK" (Get-CapturedDomainsJson)
            }
            "POST /domains/capture/stop" {
                $script:domCaptureActive = $false
                Send-HttpResponse $client 200 "OK" '{"ok":true}'
            }
            "POST /diag/leaks" {
                Send-HttpResponse $client 200 "OK" (Invoke-LeakAndIpCheckJson)
            }
            "POST /geodata/update" {
                if ($null -ne $script:geodataWorkerProc -and (-not $script:geodataWorkerProc.HasExited)) {
                    Send-HttpResponse $client 200 "OK" '{"started":false,"running":true,"message":"Обновление баз РФ уже выполняется..."}'
                } elseif (-not $script:vpnEnabled) {
                    Send-HttpResponse $client 200 "OK" '{"started":false,"running":false,"message":"Включите VPN, чтобы загрузить базы РФ"}'
                } else {
                    if (Test-Path -LiteralPath $script:geodataLastResultPath) {
                        Remove-Item -LiteralPath $script:geodataLastResultPath -Force -ErrorAction SilentlyContinue
                    }
                    Start-GeodataAutoUpdateIfDue -Force
                    Send-HttpResponse $client 200 "OK" '{"started":true,"running":true,"message":"Проверяем и загружаем geosite.dat / geoip.dat..."}'
                }
            }
            "POST /config/discord_tun/on" {
                $disc = Get-AppById "discord"
                if ($disc) { $disc.enabled = $true }
                $script:state.discord_tun_enabled = $true
                Save-State
                Sync-SingBoxAndNrpt
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/discord_tun/off" {
                $disc = Get-AppById "discord"
                if ($disc) { $disc.enabled = $false }
                $script:state.discord_tun_enabled = $false
                Save-State
                Sync-SingBoxAndNrpt
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/toggle" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $app = Get-AppById ([string]$payload.id)
                if ($null -eq $app) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"app_not_found"}'
                    return
                }
                $newEnabled = [bool]$payload.enabled
                $app.enabled = $newEnabled
                if ($app.id -eq "discord") { $script:state.discord_tun_enabled = $newEnabled }
                Save-State
                Write-DaemonLog "Toggled app '$($app.id)' -> enabled=$newEnabled"

                if ([bool]$app.enabled) {
                    Apply-BrowserAutoConfig $app
                    if ($app.id -eq "spotify") { Sync-SpotifyPrefs }
                } else {
                    Remove-BrowserAutoConfig $app
                    if ($app.id -eq "spotify") { Remove-SpotifyProxyPrefs }
                }
                Sync-AppProxyShieldPorts
                if ([int]$app.port -gt 0) {
                    try { [UnityMeshAppProxyShield]::ClosePortSessions([int]$app.port) } catch {}
                }
                if ([int]$app.http_port -gt 0) {
                    try { [UnityMeshAppProxyShield]::ClosePortSessions([int]$app.http_port) } catch {}
                }
                if ($script:vpnEnabled) {
                    if ([int]$app.port -gt 0) {
                        if (-not (Hot-UpdateXrayRouting)) {
                            Start-Xray $true | Out-Null
                        }
                    }
                    Sync-WebViewProxyPolicies
                    if (Test-AppNeedsTunSync $app) {
                        Sync-SingBoxAndNrpt
                    }
                    Flush-SystemDnsCache
                } else {
                    Sync-WebViewProxyPolicies
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/diagnose" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $app = Get-AppById ([string]$payload.id)
                if ($null -eq $app) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"app_not_found"}'
                    return
                }
                Send-HttpResponse $client 200 "OK" (Diagnose-AppTraffic $app)
            }
            "POST /apps/autofix" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $app = Get-AppById ([string]$payload.id)
                if ($null -eq $app) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"app_not_found"}'
                    return
                }
                Send-HttpResponse $client 200 "OK" (Invoke-AppAutoFix $app)
            }
            "POST /service/repair" {
                Invoke-SelfHeal -FullRepair
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /browsers/rescan" {
                $tunSigBefore = Get-TunPlanSignature (Get-ActiveTunPlan)
                $added = Sync-InstalledBrowsers -ClearIgnored
                Sync-AppProxyShieldPorts
                if ($added -and $script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    $tunSigAfter = Get-TunPlanSignature (Get-ActiveTunPlan)
                    if ($tunSigAfter -ne $tunSigBefore) {
                        Sync-SingBoxAndNrpt
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/add" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $name = ([string]$payload.name).Trim()
                $exe  = ([string]$payload.exe).Trim().Trim('"')
                $mode = ([string]$payload.mode).Trim()
                $doms = if ($null -ne $payload.domains) { ([string]$payload.domains).Trim() } else { "" }
                if ([string]::IsNullOrWhiteSpace($name) -or [string]::IsNullOrWhiteSpace($exe)) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"missing_name_or_exe"}'
                    return
                }
                if (-not (Test-SafeLocalAppExe $exe)) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_exe_path"}'
                    return
                }
                if ($mode -notin @("chromium_policy", "chromium_lnk", "chromium", "gecko", "proxy_env", "discord_tun", "serein_tun")) { $mode = "proxy_env" }

                $normExe = $exe.ToLowerInvariant()
                $exeLeaf = [System.IO.Path]::GetFileName($exe).ToLowerInvariant()
                $bSpec = Resolve-BrowserSpec $exe ""
                $script:state.ignored_exes = @($script:state.ignored_exes | Where-Object {
                    $ixLow = ([string]$_).Trim().ToLowerInvariant()
                    if ($ixLow -eq $normExe) { return $false }
                    if ($bSpec) {
                        $ixSpec = Resolve-BrowserSpec $ixLow ""
                        if ($ixSpec -and $ixSpec.key -eq $bSpec.key) { return $false }
                    }
                    return $true
                })
                if ($exeLeaf -eq "serein.exe" -or $exeLeaf.Contains("serein")) {
                    $mode = "serein_tun"
                } elseif ($exeLeaf -in @("discord.exe", "discordptb.exe", "discordcanary.exe")) {
                    $mode = "discord_tun"
                } elseif ($bSpec) {
                    $mode = $bSpec.mode
                } elseif (($mode -notin @("discord_tun", "serein_tun")) -and (Test-IsChromiumApp $exe)) {
                    $mode = "chromium"
                }

                # Reactivate/update duplicate by normalized full path, canonical browser key, or leaf fallback
                $hasDirNew = ($exe.Contains("\") -or $exe.Contains("/"))
                foreach ($existing in $script:state.apps) {
                    $exPathNorm = ([string]$existing.exe).Trim().Trim('"').ToLowerInvariant()
                    $exLeaf = [System.IO.Path]::GetFileName($exPathNorm).ToLowerInvariant()
                    $hasDirEx = ($exPathNorm.Contains("\") -or $exPathNorm.Contains("/"))
                    $exSpec = if ($bSpec) { Resolve-BrowserSpec ([string]$existing.exe) "" } else { $null }
                    $isBrowserKeyMatch = ($null -ne $bSpec -and $null -ne $exSpec -and $exSpec.key -eq $bSpec.key)
                    $isMatch = ($exPathNorm -eq $normExe) -or $isBrowserKeyMatch -or (((-not $hasDirNew) -or (-not $hasDirEx)) -and ($exLeaf -eq $exeLeaf))
                    if ($isMatch) {
                        $existing.enabled = $true
                        $idMigrated = $false
                        if ($bSpec) {
                            $existing.mode = $bSpec.mode
                            if (([string]$existing.id) -match '^app-\d+$') {
                                $safeDupKey = ($bSpec.key -replace '[^a-z0-9_-]', '')
                                if (-not [string]::IsNullOrWhiteSpace($safeDupKey)) {
                                    $canonDupId = "browser-" + $safeDupKey
                                    if ($null -eq (Get-AppById $canonDupId)) {
                                        $oldDupId = [string]$existing.id
                                        $existing.id = $canonDupId
                                        $idMigrated = $true
                                        Write-DaemonLog "Migrated legacy browser entry id=$oldDupId -> $canonDupId ('$($existing.name)')"
                                    }
                                }
                            }
                        }
                        if ($exe.Contains("\") -or $exe.Contains("/")) {
                            $existing.exe = $exe
                        }
                        if (-not [string]::IsNullOrWhiteSpace($doms)) {
                            $parsedExistingDoms = @(Parse-CleanDomains $doms)
                            if ($parsedExistingDoms.Count -gt 0) {
                                $existing.domains = ($parsedExistingDoms -join ", ")
                            }
                        }
                        Save-State
                        Apply-BrowserAutoConfig $existing
                        Sync-WebViewProxyPolicies
                        Sync-AppProxyShieldPorts
                        if ($existing.id -eq "spotify") { Sync-SpotifyPrefs }
                        if ($script:vpnEnabled) {
                            $canHotReuse = ((-not $idMigrated) -and [int]$existing.port -gt 0 -and (Test-PortListening ([int]$existing.port + 10000)))
                            if ((-not $canHotReuse) -or (-not (Hot-UpdateXrayRouting))) {
                                Start-Xray $true | Out-Null
                            }
                            if (Test-AppNeedsTunSync $existing) {
                                Sync-SingBoxAndNrpt
                            } else {
                                Flush-SystemDnsCache
                            }
                        }
                        Send-HttpResponse $client 200 "OK" (Get-StatusJson)
                        return
                    }
                }

                # Promote matching built-in entry if manually added after being hidden/newly installed
                $builtinMap = @{ "discord.exe" = "discord"; "serein.exe" = "serein"; "spotify.exe" = "spotify"; "telegram.exe" = "telegram" }
                if ($builtinMap.ContainsKey($exeLeaf)) {
                    $bId = $builtinMap[$exeLeaf]
                    $defEntry = (New-DefaultApps $true | Where-Object { $_.id -eq $bId } | Select-Object -First 1)
                    if ($defEntry) {
                        $defEntry.exe = $exe
                        $defEntry.enabled = $true
                        $script:state.apps = @($defEntry) + @($script:state.apps)
                        Save-State
                        if ($bId -eq "spotify") { Sync-SpotifyPrefs }
                        Sync-WebViewProxyPolicies
                        Sync-AppProxyShieldPorts
                        if ($script:vpnEnabled) {
                            Start-Xray $true | Out-Null
                            Sync-SingBoxAndNrpt
                        }
                        Send-HttpResponse $client 200 "OK" (Get-StatusJson)
                        return
                    }
                }

                $preset = if ($bSpec) { $null } else { Resolve-CustomAppPreset $exe }
                $parsedDoms = @(Parse-CleanDomains $doms)
                if ($parsedDoms.Count -eq 0 -and $preset -and $preset.domains) {
                    $parsedDoms = @(Parse-CleanDomains ([string]$preset.domains))
                }
                $cleanDoms = $parsedDoms -join ", "

                $port = 0
                $httpPort = 0
                if ($bSpec -and $bSpec.key -eq "zen") {
                    $used10808 = $false
                    foreach ($exA in $script:state.apps) { if ([int]$exA.port -eq 10808) { $used10808 = $true } }
                    if (-not $used10808) {
                        $port = 10808
                        $httpPort = 10809
                    }
                }
                if ($port -le 0) {
                    $port = Allocate-CustomPort
                    if ($port -le 0) {
                        Send-HttpResponse $client 409 "Conflict" '{"error":"port_pool_exhausted"}'
                        return
                    }
                    $httpPort = $port + 100
                }
                if ($bSpec) {
                    $safeKey = ($bSpec.key -replace '[^a-z0-9_-]', '')
                    if ([string]::IsNullOrWhiteSpace($safeKey)) { $safeKey = "custom" }
                    $newId = "browser-" + $safeKey
                    if ($null -ne (Get-AppById $newId)) {
                        $newId = "browser-" + $safeKey + "-" + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
                    }
                } else {
                    $newId = "app-" + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
                }

                $newApp = [ordered]@{
                    id          = $newId
                    name        = $name
                    exe         = $exe
                    mode        = $mode
                    port        = $port
                    http_port   = $httpPort
                    enabled     = $true
                    builtin     = $false
                    domains     = $cleanDoms
                    extra_cidrs = ""
                }
                $script:state.apps = @($script:state.apps) + @($newApp)
                Save-State
                Apply-BrowserAutoConfig $newApp
                Sync-WebViewProxyPolicies
                Sync-AppProxyShieldPorts
                Write-DaemonLog "Added custom app id=$newId name='$name' exe='$exe' mode=$mode port=$port http=$httpPort domains='$cleanDoms'"

                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    if (Test-AppNeedsTunSync $newApp) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/remove" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $targetId = [string]$payload.id
                $app = Get-AppById $targetId
                if ($null -eq $app -or [bool]$app.builtin) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"cannot_remove"}'
                    return
                }
                $needsTunOnRem = Test-AppNeedsTunSync $app
                $remExe = ([string]$app.exe).Trim().ToLowerInvariant()
                if (-not [string]::IsNullOrWhiteSpace($remExe) -and ($script:state.ignored_exes -notcontains $remExe)) {
                    $script:state.ignored_exes = @($script:state.ignored_exes) + @($remExe)
                }
                Remove-BrowserAutoConfig $app
                $script:state.apps = @($script:state.apps | Where-Object { $_.id -ne $targetId })
                Save-State
                Write-DaemonLog "Removed custom app id=$targetId name='$($app.name)'"

                Sync-WebViewProxyPolicies
                Sync-AppProxyShieldPorts
                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    if ($needsTunOnRem) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "GET /subscriptions" {
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/add" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload -or [string]::IsNullOrWhiteSpace([string]$payload.url)) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"missing_url"}'
                    return
                }
                $subUrl = ([string]$payload.url).Trim()
                if ($subUrl -notmatch '^https?://') {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_url"}'
                    return
                }
                $fetched = Fetch-SubscriptionPayload $subUrl
                if ($null -eq $fetched -or $fetched.uris.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"fetch_or_parse_failed"}'
                    return
                }
                $subName = ([string]$payload.name).Trim()
                if ([string]::IsNullOrWhiteSpace($subName)) {
                    $subName = if ($fetched.title) { [string]$fetched.title } else { "Подписка" }
                }
                $existing = $null
                foreach ($es in $script:subscriptions) {
                    if ($es.url -eq $subUrl) { $existing = $es; break }
                }
                if ($null -ne $existing) {
                    $curActIdAdd = [string]$script:state.active_profile
                    $oldActNodeAdd = Get-ProfileById $curActIdAdd
                    $oldActUriAdd = if ($oldActNodeAdd -and $oldActNodeAdd.sub_id -eq $existing.id) { [string]$oldActNodeAdd.uri } else { "" }
                    $oldRtt = @{}
                    foreach ($on in $existing.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                    $candExisting = @{
                        id            = $existing.id
                        excluded_keys = $existing.excluded_keys
                        raw_uris      = ([System.Collections.ArrayList]@($fetched.uris))
                        nodes         = (New-Object System.Collections.ArrayList)
                    }
                    Rebuild-SubscriptionNodes $candExisting $oldRtt
                    if ($candExisting.nodes.Count -eq 0) {
                        Send-HttpResponse $client 400 "Bad Request" '{"error":"no_valid_nodes"}'
                        return
                    }
                    $existing.raw_uris = $candExisting.raw_uris
                    $existing.nodes = $candExisting.nodes
                    if ($subName -and (-not [string]::IsNullOrWhiteSpace([string]$payload.name) -or $fetched.title)) {
                        $existing.name = $subName
                    }
                    $existing.updated_at = (Get-Date -Format "yyyy-MM-dd HH:mm")
                    Save-Subscriptions
                    if ($curActIdAdd.StartsWith("sub_" + $existing.id + "_")) {
                        $newActNodeAdd = Get-ProfileById $curActIdAdd
                        $actChangedAdd = ($null -eq $newActNodeAdd) -or ([string]$newActNodeAdd.uri -ne $oldActUriAdd)
                        if ($actChangedAdd) {
                            if ($null -eq $newActNodeAdd) {
                                if ([string]$script:state.preferred_profile -eq $curActIdAdd) {
                                    $script:state.preferred_profile = "sub_auto_" + $existing.id
                                }
                                $script:state.active_profile = [string]$existing.nodes[0].id
                                $script:vpnServerHost = [string]$existing.nodes[0].host
                                Save-State
                            }
                            if ($script:vpnEnabled) {
                                if ($null -eq $newActNodeAdd) {
                                    $null = Select-WorkingSubAutoProfile $existing.id "subscription updated (active node removed)" ""
                                }
                                Start-Xray $true | Out-Null
                                if ([bool]$script:state.full_vpn) { Sync-SingBoxAndNrpt } else { Flush-SystemDnsCache }
                            }
                        }
                    }
                    Write-DaemonLog "Updated existing subscription id=$($existing.id) nodes=$($existing.nodes.Count)"
                    Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
                    return
                }
                $newId = "s" + ([Guid]::NewGuid().ToString("N").Substring(0, 6))
                $newSub = @{
                    id            = $newId
                    name          = $subName
                    url           = $subUrl
                    updated_at    = (Get-Date -Format "yyyy-MM-dd HH:mm")
                    excluded_keys = (New-Object System.Collections.ArrayList)
                    raw_uris      = ([System.Collections.ArrayList]@($fetched.uris))
                    nodes         = (New-Object System.Collections.ArrayList)
                }
                Rebuild-SubscriptionNodes $newSub $null
                if ($newSub.nodes.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"no_valid_nodes"}'
                    return
                }
                [void]$script:subscriptions.Add($newSub)
                Save-Subscriptions
                if ([string]::IsNullOrWhiteSpace([string]$script:state.active_profile) -or ($null -eq (Get-ProfileById ([string]$script:state.active_profile)))) {
                    $script:state.preferred_profile = "auto"
                    $script:state.active_profile = [string]$newSub.nodes[0].id
                    $script:vpnServerHost = [string]$newSub.nodes[0].host
                    Save-State
                }
                Write-DaemonLog "Added subscription id=$newId name='$subName' nodes=$($newSub.nodes.Count)"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/refresh" {
                $payload = Parse-JsonBody $req.body
                $reqId = if ($null -ne $payload) { if ($payload.id) { ([string]$payload.id).Trim() } elseif ($payload.sub_id) { ([string]$payload.sub_id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $reqId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $fetched = Fetch-SubscriptionPayload ([string]$sub.url)
                if ($null -eq $fetched -or $fetched.uris.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"refresh_failed"}'
                    return
                }
                $curActIdRef = [string]$script:state.active_profile
                $oldActNodeRef = Get-ProfileById $curActIdRef
                $oldActUriRef = if ($oldActNodeRef -and $oldActNodeRef.sub_id -eq $sub.id) { [string]$oldActNodeRef.uri } else { "" }
                $oldRtt = @{}
                foreach ($on in $sub.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                $candSub = @{
                    id            = $sub.id
                    excluded_keys = $sub.excluded_keys
                    raw_uris      = ([System.Collections.ArrayList]@($fetched.uris))
                    nodes         = (New-Object System.Collections.ArrayList)
                }
                Rebuild-SubscriptionNodes $candSub $oldRtt
                if ($candSub.nodes.Count -eq 0 -and $candSub.excluded_keys.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"no_valid_nodes"}'
                    return
                }
                $sub.raw_uris = $candSub.raw_uris
                $sub.nodes = $candSub.nodes
                $sub.updated_at = (Get-Date -Format "yyyy-MM-dd HH:mm")
                Save-Subscriptions
                if ($curActIdRef.StartsWith("sub_" + $sub.id + "_") -or [string]$script:state.preferred_profile -eq ("sub_auto_" + $sub.id)) {
                    $newActNodeRef = Get-ProfileById $curActIdRef
                    $actAffectedRef = ($curActIdRef.StartsWith("sub_" + $sub.id + "_") -and (($null -eq $newActNodeRef) -or ([string]$newActNodeRef.uri -ne $oldActUriRef)))
                    if ($actAffectedRef) {
                        if ($sub.nodes.Count -gt 0) {
                            if ($null -eq $newActNodeRef) {
                                if ([string]$script:state.preferred_profile -eq $curActIdRef) {
                                    $script:state.preferred_profile = "sub_auto_" + $sub.id
                                }
                                $script:state.active_profile = [string]$sub.nodes[0].id
                                $script:vpnServerHost = [string]$sub.nodes[0].host
                                Save-State
                            }
                            if ($script:vpnEnabled) {
                                if ($null -eq $newActNodeRef) {
                                    $null = Select-WorkingSubAutoProfile $sub.id "subscription refreshed (active node removed)" ""
                                }
                                Start-Xray $true | Out-Null
                                if ([bool]$script:state.full_vpn) { Sync-SingBoxAndNrpt } else { Flush-SystemDnsCache }
                            }
                        } else {
                            $script:state.preferred_profile = "auto"
                            $remNodesRef = @(Get-AllSubscriptionNodes)
                            if ($remNodesRef.Count -gt 0) {
                                $script:state.active_profile = [string]$remNodesRef[0].id
                                $script:vpnServerHost = [string]$remNodesRef[0].host
                                Save-State
                                if ($script:vpnEnabled) {
                                    $null = Select-WorkingProfile "subscription refreshed (0 active nodes left)" $false $false $true
                                    Start-Xray $true | Out-Null
                                    if ([bool]$script:state.full_vpn) { Sync-SingBoxAndNrpt } else { Flush-SystemDnsCache }
                                }
                            } else {
                                $script:state.active_profile = ""
                                $script:vpnServerHost = ""
                                Save-State
                                if ($script:vpnEnabled) { Disable-Vpn }
                            }
                        }
                    }
                }
                Write-DaemonLog "Refreshed subscription id=$($sub.id) active=$($sub.nodes.Count) excluded=$($sub.excluded_keys.Count)"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/delete" {
                $payload = Parse-JsonBody $req.body
                $reqId = if ($null -ne $payload) { if ($payload.id) { ([string]$payload.id).Trim() } elseif ($payload.sub_id) { ([string]$payload.sub_id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $reqId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                [void]$script:subscriptions.Remove($sub)
                Save-Subscriptions

                $curPref = [string]$script:state.preferred_profile
                $curAct = [string]$script:state.active_profile
                $needReconfigure = ($curPref -eq ("sub_auto_" + $reqId) -or $curPref.StartsWith("sub_" + $reqId + "_") -or $curAct.StartsWith("sub_" + $reqId + "_"))
                if ($needReconfigure) {
                    $script:state.preferred_profile = "auto"
                    $remNodes = @(Get-AllSubscriptionNodes)
                    if ($remNodes.Count -gt 0) {
                        $script:state.active_profile = [string]$remNodes[0].id
                        $script:vpnServerHost = [string]$remNodes[0].host
                        Save-State
                        if ($script:vpnEnabled) {
                            $null = Select-WorkingProfile "subscription deleted" $false $false $true
                            Start-Xray $true | Out-Null
                            if ([bool]$script:state.full_vpn) {
                                Sync-SingBoxAndNrpt
                            } else {
                                Flush-SystemDnsCache
                            }
                        }
                    } else {
                        $script:state.active_profile = ""
                        $script:vpnServerHost = ""
                        Save-State
                        if ($script:vpnEnabled) {
                            Disable-Vpn
                        }
                    }
                }
                Write-DaemonLog "Deleted subscription id=$reqId"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/nodes/exclude" {
                $payload = Parse-JsonBody $req.body
                $subId = if ($null -ne $payload) { ([string]$payload.sub_id).Trim() } else { "" }
                $sub = Get-SubscriptionById $subId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $keysToExclude = @{}
                foreach ($k in @($payload.keys)) {
                    $ks = ([string]$k).Trim()
                    if (-not [string]::IsNullOrWhiteSpace($ks)) {
                        $keysToExclude[$ks] = $true
                        if ($sub.excluded_keys -notcontains $ks) {
                            [void]$sub.excluded_keys.Add($ks)
                        }
                    }
                }
                $oldRtt = @{}
                foreach ($on in $sub.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                Rebuild-SubscriptionNodes $sub $oldRtt
                Save-Subscriptions

                $curPref = [string]$script:state.preferred_profile
                $curAct = [string]$script:state.active_profile
                $activeWasDeleted = $false
                foreach ($ek in $keysToExclude.Keys) {
                    $delNodeId = "sub_" + $subId + "_" + $ek
                    if ($curPref -eq $delNodeId -or $curAct -eq $delNodeId) {
                        $activeWasDeleted = $true
                        break
                    }
                }
                if ($activeWasDeleted) {
                    if ($sub.nodes.Count -gt 0) {
                        if ($curPref -ne ("sub_auto_" + $subId)) {
                            $script:state.preferred_profile = "sub_auto_" + $subId
                        }
                        if ($script:vpnEnabled) {
                            $okSubEx = Select-WorkingSubAutoProfile $subId "active node excluded" ""
                            if (-not $okSubEx) {
                                $script:state.active_profile = [string]$sub.nodes[0].id
                                $script:vpnServerHost = [string]$sub.nodes[0].host
                                Save-State
                            }
                            Start-Xray $true | Out-Null
                            if ([bool]$script:state.full_vpn) {
                                Sync-SingBoxAndNrpt
                            } else {
                                Flush-SystemDnsCache
                            }
                        } else {
                            $script:state.active_profile = [string]$sub.nodes[0].id
                            Save-State
                        }
                    } else {
                        $script:state.preferred_profile = "auto"
                        $remNodesEx = @(Get-AllSubscriptionNodes)
                        if ($remNodesEx.Count -gt 0) {
                            $script:state.active_profile = [string]$remNodesEx[0].id
                            $script:vpnServerHost = [string]$remNodesEx[0].host
                            Save-State
                            if ($script:vpnEnabled) {
                                $null = Select-WorkingProfile "all sub nodes excluded" $false $false $true
                                Start-Xray $true | Out-Null
                                if ([bool]$script:state.full_vpn) {
                                    Sync-SingBoxAndNrpt
                                } else {
                                    Flush-SystemDnsCache
                                }
                            }
                        } else {
                            $script:state.active_profile = ""
                            $script:vpnServerHost = ""
                            Save-State
                            if ($script:vpnEnabled) {
                                Disable-Vpn
                            }
                        }
                    }
                }
                Write-DaemonLog "Excluded $($keysToExclude.Count) node(s) from subscription id=$subId (remaining=$($sub.nodes.Count))"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/nodes/restore" {
                $payload = Parse-JsonBody $req.body
                $subId = if ($null -ne $payload) { if ($payload.sub_id) { ([string]$payload.sub_id).Trim() } elseif ($payload.id) { ([string]$payload.id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $subId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $sub.excluded_keys = New-Object System.Collections.ArrayList
                $oldRtt = @{}
                foreach ($on in $sub.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                Rebuild-SubscriptionNodes $sub $oldRtt
                Save-Subscriptions
                Write-DaemonLog "Restored excluded nodes for subscription id=$subId (total=$($sub.nodes.Count))"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/probe" {
                $payload = Parse-JsonBody $req.body
                $subId = if ($null -ne $payload) { if ($payload.sub_id) { ([string]$payload.sub_id).Trim() } elseif ($payload.id) { ([string]$payload.id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $subId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $null = Test-NodesTcpFast @($sub.nodes) 1800 -ForceProbe
                Write-DaemonLog "Probed subscription id=$subId nodes=$($sub.nodes.Count)"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            default {
                Send-HttpResponse $client 404 "Not Found" '{"error":"not_found"}'
            }
        }
}

function Handle-PendingControlRequest($preq) {
    if ($null -eq $preq) { return }
    $client = $preq.Client
    try {
        Invoke-ControlRoute $client ([string]$preq.Method) ([string]$preq.Path) ([string]$preq.Body)
    } catch {
        Write-DaemonLog "ERROR handling control request: $_"
        try { Send-HttpResponse $client 500 "Internal Server Error" '{"error":"internal_error"}' } catch {}
    } finally {
        try { Publish-StatusSnapshot } catch {}
        try {
            if ($null -ne $client) { $client.Close() }
        } catch {}
    }
}

function Handle-ControlRequest($client) {
    try {
        $client.ReceiveTimeout = 2000
        $client.SendTimeout = 65000
        $stream = $client.GetStream()
        $req = Read-RawHttpRequest $stream
        if ($null -eq $req) { return }
        if ($req.Contains("error_code")) {
            Send-HttpResponse $client ([int]$req.error_code) ([string]$req.error_text) ('{"error":"' + (Escape-JsonAscii ([string]$req.error_msg)) + '"}')
            return
        }

        $reqToken = ""
        if ($req.headers.ContainsKey("x-unitymesh-token")) {
            $reqToken = $req.headers["x-unitymesh-token"]
        }
        if ([string]::IsNullOrEmpty($authToken) -or (-not ($reqToken -ceq $authToken))) {
            Send-HttpResponse $client 403 "Forbidden" '{"error":"forbidden"}'
            return
        }

        Invoke-ControlRoute $client ([string]$req.method) ([string]$req.path) ([string]$req.body)
    } catch {
        Write-DaemonLog "ERROR handling control request: $_"
        try { Send-HttpResponse $client 500 "Internal Server Error" '{"error":"internal_error"}' } catch {}
    } finally {
        try { Publish-StatusSnapshot } catch {}
        try { $client.Close() } catch {}
    }
}

function Drain-PendingStatusRequests {
    try {
        Publish-StatusSnapshot
        $drainCnt = 0
        $preq = $null
        while ($drainCnt -lt 16 -and (-not $script:daemonShutdownRequested) -and [UnityMeshControlHttpServer]::TryDequeue([ref]$preq)) {
            Handle-PendingControlRequest $preq
            $drainCnt++
        }
    } catch {}
}
