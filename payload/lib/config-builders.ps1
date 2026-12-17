
function Build-XrayInboundsInfo {
    $inbounds = @()
    # Internal dedicated inbounds (always follow global VPN state)
    $inbounds += '{"tag":"in-singbox","listen":"127.0.0.1","port":20812,"protocol":"socks","settings":{"auth":"noauth","udp":true,"ip":"127.0.0.1"},"sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}'
    $inbounds += '{"tag":"in-diag-http","listen":"127.0.0.1","port":10894,"protocol":"http"}'

    $seenPorts = @{ 20812 = $true; 10894 = $true; 10819 = $true }
    $proxyTags = @("in-singbox", "in-diag-http")
    $directTags = @()

    $has10808 = $false
    foreach ($a in $script:state.apps) {
        if ([int]$a.port -eq 10808) { $has10808 = $true }
    }
    if (-not $has10808) {
        $seenPorts[20808] = $true
        $inbounds += '{"tag":"in-socks-default","listen":"127.0.0.1","port":20808,"protocol":"socks","settings":{"auth":"noauth","udp":true,"ip":"127.0.0.1"},"sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}'
        $proxyTags += "in-socks-default"
    }

    foreach ($a in $script:state.apps) {
        if ([int]$a.port -le 0) { continue }
        $sPort = [int]$a.port + 10000
        if (-not $seenPorts.ContainsKey($sPort)) {
            $seenPorts[$sPort] = $true
            $tagSocks = "in-" + $a.id
            $inbounds += ('{{"tag":"{0}","listen":"127.0.0.1","port":{1},"protocol":"socks","settings":{{"auth":"noauth","udp":true,"ip":"127.0.0.1"}},"sniffing":{{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}}}' -f (Escape-JsonAscii $tagSocks), $sPort)
            if ([bool]$a.enabled -or ([int]$a.port -eq 10808)) { $proxyTags += $tagSocks } else { $directTags += $tagSocks }
        }

        if ([int]$a.http_port -gt 0) {
            $hPort = [int]$a.http_port + 10000
            if (-not $seenPorts.ContainsKey($hPort)) {
                $seenPorts[$hPort] = $true
                $tagHttp = "in-" + $a.id + "-http"
                $inbounds += ('{{"tag":"{0}","listen":"127.0.0.1","port":{1},"protocol":"http","sniffing":{{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}}}' -f (Escape-JsonAscii $tagHttp), $hPort)
                if ([bool]$a.enabled) { $proxyTags += $tagHttp } else { $directTags += $tagHttp }
            }
        }
    }

    return [ordered]@{
        inbounds   = $inbounds
        proxyTags  = $proxyTags
        directTags = $directTags
    }
}

function Build-XrayRoutingRules([string[]]$proxyTags, [string[]]$directTags, [bool]$includeApiRule) {
    $rules = @()
    if ($includeApiRule) {
        $rules += '{"ruleTag":"api-rule","type":"field","inboundTag":["api-in"],"outboundTag":"api"}'
    }
    $rules += '{"type":"field","ip":["127.0.0.0/8","10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","169.254.0.0/16","100.64.0.0/10","::1/128","fe80::/10","fc00::/7"],"outboundTag":"direct"}'
    if ($directTags.Count -gt 0) {
        $rules += ('{{"type":"field","inboundTag":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $directTags))
    }
    if ($script:state.custom_direct_domains -and $script:state.custom_direct_domains.Count -gt 0) {
        $custDirect = @()
        foreach ($cd in $script:state.custom_direct_domains) {
            if (-not [string]::IsNullOrWhiteSpace($cd)) { $custDirect += ("domain:" + $cd) }
        }
        if ($custDirect.Count -gt 0) {
            $rules += ('{{"type":"field","domain":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $custDirect))
        }
    }
    if ($script:aiBypassDomains -and $script:aiBypassDomains.Count -gt 0) {
        $aiDirect = @()
        foreach ($ad in $script:aiBypassDomains) {
            if (-not [string]::IsNullOrWhiteSpace($ad)) { $aiDirect += ("domain:" + $ad) }
        }
        if ($aiDirect.Count -gt 0) {
            $rules += ('{{"type":"field","domain":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $aiDirect))
        }
    }
    if ($script:state.custom_proxy_domains -and $script:state.custom_proxy_domains.Count -gt 0 -and $proxyTags.Count -gt 0) {
        $custProxy = @()
        foreach ($cp in $script:state.custom_proxy_domains) {
            if (-not [string]::IsNullOrWhiteSpace($cp) -and (-not (Test-IsAiBypassDomain $cp))) { $custProxy += ("domain:" + $cp) }
        }
        if ($custProxy.Count -gt 0) {
            $rules += ('{{"type":"field","inboundTag":{0},"domain":{1},"outboundTag":"proxy"}}' -f (Format-JsonStringArray $proxyTags), (Format-JsonStringArray $custProxy))
        }
    }
    if (-not [bool]$script:state.full_vpn) {
        $rules += '{"type":"field","ip":["128.116.0.0/17"],"outboundTag":"direct"}'
        $rules += '{"type":"field","domain":["domain:roblox.com","domain:robloxlabs.com","domain:rblx.co"],"outboundTag":"direct"}'
    }
    if ([bool]$script:state.bypass_ru) {
        $ruDomains = @(
            "domain:ru", "domain:su", "domain:xn--p1ai", "domain:moscow", "domain:xn--80adxhks",
            "domain:xn--p1acf", "domain:tatar", "domain:xn--d1acj3b",
            "domain:ozonusercontent.com", "domain:ozon.st", "domain:ozon.travel", "domain:ozon.tech", "domain:ozon.com",
            "domain:wbbasket.ru", "domain:wbstatic.net",
            "domain:vk.com", "domain:vk.me", "domain:userapi.com", "domain:vkuservideo.net", "domain:vkuseraudio.net",
            "domain:vk-cdn.net", "domain:vk-portal.net", "domain:mycdn.me",
            "domain:yandex.com", "domain:yandex.net", "domain:yastatic.net",
            "domain:avito.st",
            "domain:sberbank.com", "domain:tinkoff.com", "domain:alfabank.com",
            "domain:2gis.com", "domain:2gis.biz", "domain:ok.me", "domain:habr.com",
            "domain:ivi.tv", "domain:premier.one", "domain:smailru.net", "domain:pobeda.aero",
            "domain:lenta.com", "domain:moex.com", "domain:stepik.org",
            "domain:megafon.com", "domain:mts.com", "domain:beeline.com"
        )
        if (Test-Path (Join-Path $binDir "geosite.dat")) {
            $ruDomains += "geosite:category-ru"
            $ruDomains += "geosite:category-gov-ru"
        }
        $rules += ('{{"type":"field","domain":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $ruDomains))
        if (Test-Path (Join-Path $binDir "geoip.dat")) {
            $rules += '{"type":"field","ip":["geoip:ru"],"outboundTag":"direct"}'
        }
    }
    if ($proxyTags.Count -gt 0) {
        $rules += ('{{"type":"field","inboundTag":{0},"outboundTag":"proxy"}}' -f (Format-JsonStringArray $proxyTags))
    }
    return '{{"domainStrategy":"AsIs","rules":[{0}]}}' -f ($rules -join ",")
}

function Test-IsPrivateHostAddress([string]$addr) {
    if ([string]::IsNullOrWhiteSpace($addr)) { return $false }
    $clean = $addr.Trim().Trim('[', ']')
    [System.Net.IPAddress]$ip = $null
    if (-not [System.Net.IPAddress]::TryParse($clean, [ref]$ip)) { return $false }
    if ($ip.IsIPv4MappedToIPv6) { $ip = $ip.MapToIPv4() }
    if ([System.Net.IPAddress]::IsLoopback($ip)) { return $true }
    $b = $ip.GetAddressBytes()
    if ($ip.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork -and $b.Length -eq 4) {
        if ($b[0] -eq 10) { return $true }
        if ($b[0] -eq 172 -and $b[1] -ge 16 -and $b[1] -le 31) { return $true }
        if ($b[0] -eq 192 -and $b[1] -eq 168) { return $true }
        if ($b[0] -eq 169 -and $b[1] -eq 254) { return $true }
        return $false
    }
    if ($ip.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetworkV6 -and $b.Length -eq 16) {
        if (($b[0] -band 0xFE) -eq 0xFC) { return $true }
        if ($b[0] -eq 0xFE -and ($b[1] -band 0xC0) -eq 0x80) { return $true }
    }
    return $false
}

function Test-IsValidBase64Bytes([string]$val, [int]$expectedLen, [switch]$RawUrl) {
    if ([string]::IsNullOrWhiteSpace($val)) { return $false }
    $s = $val.Trim()
    if ($RawUrl) {
        if ($s -notmatch '^[A-Za-z0-9_-]+$') { return $false }
        $s = $s.Replace('-', '+').Replace('_', '/')
        while (($s.Length % 4) -ne 0) { $s += "=" }
    } else {
        if ($s -notmatch '^[A-Za-z0-9+/=]+$' -or (($s.Length % 4) -ne 0)) { return $false }
    }
    try {
        $rawBytes = [Convert]::FromBase64String($s)
        return ($null -ne $rawBytes -and $rawBytes.Length -eq $expectedLen)
    } catch {
        return $false
    }
}

function Build-SubXrayStreamSettings($qMap, [string]$defaultHost, [string]$scheme) {
    $net = if ($qMap["type"]) { $qMap["type"].Trim().ToLowerInvariant() } else { "tcp" }
    if ($net -eq "raw") { $net = "tcp" }
    if ($net -notin @("tcp", "ws", "grpc", "xhttp", "splithttp", "httpupgrade", "kcp")) { return $null }
    $sec = if ($qMap["security"]) { $qMap["security"].Trim().ToLowerInvariant() } else { "none" }
    if ($scheme -eq "trojan" -and $sec -eq "none" -and $qMap["security"] -ne "none") { $sec = "tls" }

    $validFps = @("chrome", "firefox", "safari", "ios", "android", "edge", "360", "qq", "random", "randomized", "")
    $fpRaw = if ($qMap["fp"]) { ([string]$qMap["fp"]).Trim().ToLowerInvariant() } else { "chrome" }
    $fpVal = if ($validFps -contains $fpRaw) { $(if ($fpRaw -eq "") { "chrome" } else { $fpRaw }) } else { "chrome" }

    $ss = [ordered]@{ network = $net }
    if ($net -eq "ws") {
        $wsSet = [ordered]@{ path = $(if ($qMap["path"]) { $qMap["path"] } else { "/" }) }
        if ($qMap["host"]) { $wsSet.host = $qMap["host"] }
        $ss.wsSettings = $wsSet
    } elseif ($net -eq "grpc") {
        $grpcSet = [ordered]@{ serviceName = $(if ($qMap["servicename"]) { $qMap["servicename"] } else { "" }) }
        if ($qMap["mode"] -eq "multi") { $grpcSet.multiMode = $true }
        $ss.grpcSettings = $grpcSet
    } elseif ($net -eq "xhttp" -or $net -eq "splithttp") {
        $ss.network = "xhttp"
        $xModeRaw = if ($qMap["mode"]) { ([string]$qMap["mode"]).Trim().ToLowerInvariant() } else { "auto" }
        $xMode = if ($xModeRaw -in @("auto", "packet-up", "stream-up", "stream-one")) { $xModeRaw } else { "auto" }
        $xhSet = [ordered]@{
            path = $(if ($qMap["path"]) { $qMap["path"] } else { "/" })
            mode = $xMode
        }
        if ($qMap["host"]) { $xhSet.host = $qMap["host"] }
        $ss.xhttpSettings = $xhSet
    } elseif ($net -eq "httpupgrade") {
        $huSet = [ordered]@{ path = $(if ($qMap["path"]) { $qMap["path"] } else { "/" }) }
        if ($qMap["host"]) { $huSet.host = $qMap["host"] }
        $ss.httpupgradeSettings = $huSet
    }

    if ($sec -eq "reality") {
        $pbkVal = if ($qMap["pbk"]) { ([string]$qMap["pbk"]).Trim().TrimEnd('=') } else { "" }
        if ($pbkVal.Length -ne 43 -or (-not (Test-IsValidBase64Bytes $pbkVal 32 -RawUrl))) { return $null }
        $sidVal = if ($qMap["sid"]) { ([string]$qMap["sid"]).Trim() } else { "" }
        if ($sidVal -ne "" -and ($sidVal -notmatch '^([0-9a-fA-F]{2}){1,8}$')) { return $null }
        $spxVal = if ($qMap["spx"]) { [string]$qMap["spx"] } else { "/" }
        if ($spxVal -match '%(?![0-9A-Fa-f]{2})') { $spxVal = "/" }
        $ss.security = "reality"
        $ss.realitySettings = [ordered]@{
            fingerprint = $fpVal
            serverName  = $(if ($qMap["sni"]) { $qMap["sni"] } else { $defaultHost })
            publicKey   = $pbkVal
            shortId     = $sidVal
            spiderX     = $spxVal
        }
    } elseif ($sec -eq "tls") {
        $ss.security = "tls"
        $tlsSet = [ordered]@{
            serverName  = $(if ($qMap["sni"]) { $qMap["sni"] } elseif ($qMap["host"]) { $qMap["host"] } else { $defaultHost })
            fingerprint = $fpVal
        }
        if ($qMap["alpn"]) {
            $alpnArr = @($qMap["alpn"] -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne "" })
            if ($alpnArr.Count -gt 0) { $tlsSet.alpn = $alpnArr }
        }
        if ($qMap["allowinsecure"] -eq "1" -or $qMap["allowinsecure"] -eq "true" -or $qMap["insecure"] -eq "1" -or $qMap["insecure"] -eq "true") {
            $tlsSet.allowInsecure = $true
        }
        $ss.tlsSettings = $tlsSet
    }

    $ss.sockopt = [ordered]@{ tcpKeepAliveIdle = 15; tcpKeepAliveInterval = 5; tcpNoDelay = $true }
    return $ss
}

function Build-SubXrayOutboundObject($prof, [string]$tag = "proxy") {
    if ($null -eq $prof -or $prof.is_sub -ne $true -or $prof.network -eq "hy2_udp") {
        return $null
    }
    $parsedNode = Parse-SubscriptionUri ([string]$prof.uri) ([string]$prof.sub_id) 0
    if ($null -eq $parsedNode) { return $null }
    $pHost = [string]$prof.host
    $pPort = [int]$prof.port
    $ob = $null
    if ($prof.scheme -eq "vless") {
        $qMap = $parsedNode.info.query
        $vlessId = ([string]$parsedNode.info.user).Trim()
        if ([string]::IsNullOrWhiteSpace($vlessId)) { return $null }
        $ssObj = Build-SubXrayStreamSettings $qMap $pHost "vless"
        if ($null -eq $ssObj) { return $null }
        $encStr = if ($qMap["encryption"]) { ([string]$qMap["encryption"]).Trim() } else { "none" }
        $encLow = $encStr.ToLowerInvariant()
        if ($encLow -ne "none" -and ($encLow -notmatch '^mlkem768x25519plus\.')) { return $null }
        $secKind = if ($ssObj.Contains("security")) { [string]$ssObj.security } else { "none" }
        if ($secKind -eq "none" -and $encLow -eq "none" -and (-not (Test-IsPrivateHostAddress $pHost))) {
            return $null
        }
        $userObj = [ordered]@{ id = $vlessId; encryption = $encStr }
        $flowVal = if ($qMap["flow"]) { ([string]$qMap["flow"]).Trim() } else { "" }
        if (-not [string]::IsNullOrWhiteSpace($flowVal) -and $flowVal.ToLowerInvariant() -in @("xtls-rprx-vision", "xtls-rprx-vision-udp443")) {
            if (($ssObj.network -eq "tcp") -and ($secKind -in @("tls", "reality"))) {
                $userObj.flow = $flowVal
            }
        }
        $ob = [ordered]@{
            tag            = $tag
            protocol       = "vless"
            settings       = [ordered]@{ vnext = @( [ordered]@{ address = $pHost; port = $pPort; users = @( $userObj ) } ) }
            streamSettings = $ssObj
        }
    } elseif ($prof.scheme -eq "trojan") {
        $qMap = $parsedNode.info.query
        $trPass = [string]$parsedNode.info.user
        if ([string]::IsNullOrWhiteSpace($trPass)) { return $null }
        $ssObj = Build-SubXrayStreamSettings $qMap $pHost "trojan"
        if ($null -eq $ssObj) { return $null }
        $secKind = if ($ssObj.Contains("security")) { [string]$ssObj.security } else { "none" }
        if ($secKind -eq "none" -and (-not (Test-IsPrivateHostAddress $pHost))) {
            return $null
        }
        $ob = [ordered]@{
            tag            = $tag
            protocol       = "trojan"
            settings       = [ordered]@{ servers = @( [ordered]@{ address = $pHost; port = $pPort; password = $trPass } ) }
            streamSettings = $ssObj
        }
    } elseif ($prof.scheme -eq "vmess") {
        $vm = $parsedNode.info
        if ($vm.ContainsKey("uuid")) {
            $qMap = @{ type = $vm.type; security = $vm.security; path = $vm.path; host = $vm.host; sni = $vm.sni; fp = $vm.fp; alpn = $vm.alpn; servicename = $vm.servicename; mode = $vm.mode; allowinsecure = $vm.allowinsecure }
            $vmId = ([string]$vm.uuid).Trim()
            $vmAid = [int]$vm.aid
            $vmScy = if ($vm.scy) { [string]$vm.scy } else { "auto" }
        } else {
            $qMap = $vm.query
            $vmId = ([string]$vm.user).Trim()
            $vmAid = if ($qMap -and $qMap["aid"]) { [int]$qMap["aid"] } else { 0 }
            $vmScy = if ($qMap -and $qMap["scy"]) { [string]$qMap["scy"] } else { "auto" }
        }
        [Guid]$parsedGuid = [Guid]::Empty
        if ([string]::IsNullOrWhiteSpace($vmId) -or (-not [Guid]::TryParse($vmId, [ref]$parsedGuid))) { return $null }
        $ssObj = Build-SubXrayStreamSettings $qMap $pHost "vmess"
        if ($null -eq $ssObj) { return $null }
        $ob = [ordered]@{
            tag            = $tag
            protocol       = "vmess"
            settings       = [ordered]@{ vnext = @( [ordered]@{ address = $pHost; port = $pPort; users = @( [ordered]@{ id = $vmId; alterId = $vmAid; security = $vmScy } ) } ) }
            streamSettings = $ssObj
        }
    } elseif ($prof.scheme -eq "ss") {
        $uParts = ([string]$parsedNode.info.user) -split ':', 2
        if ($uParts.Count -lt 2) { return $null }
        $ssMethod = ([string]$uParts[0]).Trim().ToLowerInvariant()
        $ssPass = [string]$uParts[1]
        $validSsMethods = @(
            "2022-blake3-aes-128-gcm", "2022-blake3-aes-256-gcm", "2022-blake3-chacha20-poly1305",
            "aes-256-gcm", "aes-128-gcm", "chacha20-poly1305", "chacha20-ietf-poly1305",
            "xchacha20-poly1305", "xchacha20-ietf-poly1305"
        )
        if ([string]::IsNullOrWhiteSpace($ssPass) -or ($validSsMethods -notcontains $ssMethod)) { return $null }
        if ($ssMethod.StartsWith("2022-blake3-")) {
            $reqKeyLen = if ($ssMethod -eq "2022-blake3-aes-128-gcm") { 16 } else { 32 }
            $pskParts = @($ssPass -split ':')
            if ($pskParts.Count -eq 0) { return $null }
            foreach ($pk in $pskParts) {
                if (-not (Test-IsValidBase64Bytes $pk $reqKeyLen)) { return $null }
            }
        }
        $ob = [ordered]@{
            tag      = $tag
            protocol = "shadowsocks"
            settings = [ordered]@{ servers = @( [ordered]@{ address = $pHost; port = $pPort; method = $ssMethod; password = $ssPass } ) }
        }
    }
    return $ob
}

function Build-XrayOutboundsForProfile($prof) {
    if ($null -eq $prof -or $prof.is_sub -ne $true) {
        throw "no_subscription_profile"
    }
    if ($prof.network -eq "hy2_udp") {
        return [ordered]@{
            prof          = $prof
            host          = [string]$prof.host
            port          = [int]$prof.port
            outboundsJson = '[{"tag":"proxy","protocol":"socks","settings":{"servers":[{"address":"127.0.0.1","port":10895}]}},{"tag":"direct","protocol":"freedom"}]'
        }
    }
    $pHost = [string]$prof.host
    $pPort = [int]$prof.port
    $ob = Build-SubXrayOutboundObject $prof "proxy"
    if ($null -eq $ob) {
        throw "invalid_subscription_outbound"
    }
    $obsJson = (@( $ob, [ordered]@{ tag = "direct"; protocol = "freedom" } ) | ConvertTo-Json -Depth 12 -Compress)
    return [ordered]@{
        prof          = $prof
        host          = $pHost
        port          = $pPort
        outboundsJson = $obsJson
    }
}

function Prepare-XrayRuntimeConfig([bool]$vpnOn) {
    try {
        $info = Build-XrayInboundsInfo
        $inbounds = @($info.inbounds)

        if (-not $vpnOn) {
            $inboundsJson = "[" + ($inbounds -join ",") + "]"
            $json = '{{"log":{{"loglevel":"warning","access":"none"}},"inbounds":{0},"outbounds":[{{"tag":"direct","protocol":"freedom"}}]}}' -f $inboundsJson
            Write-FileAtomicUtf8 $xrayRuntimeCfg $json -AdminOnlyAcl
            return $xrayRuntimeCfg
        }

        $actProf = Get-ActiveProfile
        if ($null -eq $actProf) {
            throw "no_subscription_nodes"
        }

        $inbounds += '{"tag":"api-in","listen":"127.0.0.1","port":10819,"protocol":"dokodemo-door","settings":{"address":"127.0.0.1"}}'
        $inboundsJson = "[" + ($inbounds -join ",") + "]"

        $built = Build-XrayOutboundsForProfile $actProf
        $prof = $built.prof
        $script:vpnServerHost = $built.host
        $script:vpnServerPort = $built.port

        $routingJson = Build-XrayRoutingRules $info.proxyTags $info.directTags $true

        $dnsServers = @(
            '{"address":"https://1.1.1.1/dns-query","skipFallback":false}',
            '{"address":"https://8.8.8.8/dns-query","skipFallback":false}'
        )
        $localDnsIp = if ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($script:cachedLocalDns -notmatch '^(127\.|172\.20\.0\.)')) { $script:cachedLocalDns } else { "77.88.8.8" }
        if ($script:aiBypassDomains -and $script:aiBypassDomains.Count -gt 0) {
            $aiDnsDoms = @($script:aiBypassDomains | ForEach-Object { "domain:" + $_ })
            $dnsServers += ('{{"address":"{0}","domains":{1},"skipFallback":false}}' -f (Escape-JsonAscii $localDnsIp), (Format-JsonStringArray $aiDnsDoms))
        }
        if ([bool]$script:state.bypass_ru) {
            $ruDns = $localDnsIp
            $ruDnsDomains = @("domain:ru", "domain:su", "domain:xn--p1ai")
            if (Test-Path (Join-Path $binDir "geosite.dat")) {
                $ruDnsDomains += "geosite:category-ru"
                $ruDnsDomains += "geosite:category-gov-ru"
            }
            $dnsServers += ('{{"address":"{0}","domains":{1},"skipFallback":true}}' -f (Escape-JsonAscii $ruDns), (Format-JsonStringArray $ruDnsDomains))
        }
        $dnsJson = '{{"queryStrategy":"UseIPv4","servers":[{0}]}}' -f ($dnsServers -join ",")
        $accessLogEsc = Escape-JsonAscii $xrayAccessLog

        $json = '{{"log":{{"loglevel":"warning","access":"{3}"}},"dns":{4},"stats":{{}},"metrics":{{"tag":"metrics_out","listen":"127.0.0.1:10814"}},"api":{{"tag":"api","services":["RoutingService"]}},"policy":{{"system":{{"statsOutboundUplink":true,"statsOutboundDownlink":true}},"levels":{{"0":{{"handshake":15,"connIdle":300,"uplinkOnly":8,"downlinkOnly":15,"bufferSize":512}}}}}},"inbounds":{0},"outbounds":{1},"routing":{2}}}' -f `
            $inboundsJson, $built.outboundsJson, $routingJson, $accessLogEsc, $dnsJson

        Write-FileAtomicUtf8 $xrayRuntimeCfg $json -AdminOnlyAcl
        Write-DaemonLog "Prepared xray runtime config (vpn=$vpnOn, profile=$($prof.id), port=$($prof.port), proxyTags=$($info.proxyTags.Count), directTags=$($info.directTags.Count))"
        return $xrayRuntimeCfg
    } catch {
        if ($vpnOn) {
            Write-DaemonLog "ERROR building xray.runtime.json for VPN mode (aborting to prevent direct leak): $_"
            return $null
        }
        Write-DaemonLog "ERROR building xray.runtime.json (direct mode), falling back: $_"
        return $xrayDirectCfg
    }
}

function Hot-UpdateXrayRouting {
    if (-not $script:vpnEnabled) { return $true }
    if ($null -eq $script:xrayProc -or $script:xrayProc.HasExited) { return $false }
    if (-not (Test-PortListening 10819)) { return $false }
    try {
        $info = Build-XrayInboundsInfo
        $routingJson = Build-XrayRoutingRules $info.proxyTags $info.directTags $true
        $rulesPayload = '{{"routing":{0}}}' -f $routingJson
        Write-FileAtomicUtf8 $xrayRulesCfg $rulesPayload -AdminOnlyAcl
        $apiOut = & $xrayExe api adrules -s 127.0.0.1:10819 -t 3 $xrayRulesCfg 2>&1
        if ($LASTEXITCODE -eq 0) {
            Write-DaemonLog "Hot-updated xray routing rules (proxyTags=$($info.proxyTags.Count), directTags=$($info.directTags.Count))"
            return $true
        }
        Write-DaemonLog "WARNING: xray api adrules failed (exit=$LASTEXITCODE): $($apiOut -join ' ')"
        return $false
    } catch {
        Write-DaemonLog "WARNING: Hot-UpdateXrayRouting exception: $_"
        return $false
    }
}

function Build-Hy2SingBoxOutboundObject($prof, [string]$tag = "hy2") {
    if ($null -eq $prof -or $prof.is_sub -ne $true -or $prof.network -ne "hy2_udp") {
        return $null
    }
    $parsedNode = Parse-SubscriptionUri ([string]$prof.uri) ([string]$prof.sub_id) 0
    if ($null -eq $parsedNode) { return $null }
    $hy2Pass = [string]$parsedNode.info.user
    if ([string]::IsNullOrWhiteSpace($hy2Pass)) { return $null }
    $qMap = $parsedNode.info.query
    $sniStr = if ($qMap["sni"]) { $qMap["sni"] } else { [string]$prof.host }
    $isInsecure = ($qMap["insecure"] -eq "1" -or $qMap["insecure"] -eq "true" -or $qMap["allowinsecure"] -eq "1" -or $qMap["allowinsecure"] -eq "true")
    $tlsObj = [ordered]@{ enabled = $true; server_name = $sniStr; alpn = @("h3") }
    if ($isInsecure) { $tlsObj.insecure = $true }
    $hy2Ob = [ordered]@{
        type        = "hysteria2"
        tag         = $tag
        server      = [string]$prof.host
        server_port = [int]$prof.port
        up_mbps     = 100
        down_mbps   = 200
        password    = $hy2Pass
        tls         = $tlsObj
    }
    $obfsType = if ($qMap["obfs"]) { ([string]$qMap["obfs"]).Trim().ToLowerInvariant() } else { "" }
    $obfsPwd  = if ($qMap["obfs-password"]) { [string]$qMap["obfs-password"] } else { "" }
    if ($obfsType -eq "salamander" -and (-not [string]::IsNullOrWhiteSpace($obfsPwd))) {
        $hy2Ob.obfs = [ordered]@{ type = "salamander"; password = $obfsPwd }
    }
    return $hy2Ob
}

function Build-Hy2SingBoxConfigJson($prof, [int]$socksPort, [int]$httpPort) {
    $inbs = @()
    if ($socksPort -gt 0) {
        $inbs += [ordered]@{ type = "socks"; tag = "socks-in"; listen = "127.0.0.1"; listen_port = $socksPort }
    }
    if ($httpPort -gt 0) {
        $inbs += [ordered]@{ type = "http"; tag = "http-in"; listen = "127.0.0.1"; listen_port = $httpPort }
    }

    $hy2Ob = Build-Hy2SingBoxOutboundObject $prof "hy2"
    if ($null -eq $hy2Ob) {
        throw "no_subscription_hy2_profile"
    }
    return ([ordered]@{ log = [ordered]@{ level = "warn" }; inbounds = $inbs; outbounds = @( $hy2Ob ); route = [ordered]@{ final = "hy2" } } | ConvertTo-Json -Depth 10 -Compress)
}

$script:hy2ActiveConfigJson = ""

function Stop-Hy2Relay {
    $script:hy2ActiveConfigJson = ""
    if ($null -ne $script:hy2Proc) {
        if (-not $script:hy2Proc.HasExited) {
            Write-DaemonLog "Stopping Hysteria2 relay PID=$($script:hy2Proc.Id)"
            Stop-Process -Id $script:hy2Proc.Id -Force -ErrorAction SilentlyContinue
            try { $script:hy2Proc.WaitForExit(2000) | Out-Null } catch {}
        }
        try { $script:hy2Proc.Dispose() } catch {}
    }
    try {
        Get-CimInstance Win32_Process -Filter "Name='sing-box.exe'" -ErrorAction SilentlyContinue | Where-Object {
            $_.ExecutablePath -eq $sbExe -and $_.CommandLine -and ($_.CommandLine -match 'hy2-relay\.json')
        } | ForEach-Object {
            Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
        }
    } catch {}
    $script:hy2Proc = $null
    $hy2Dl = (Get-MonoSec) + 1.5
    while ((Get-MonoSec) -lt $hy2Dl) {
        if (-not (Test-PortListening 10895)) { break }
        Start-Sleep -Milliseconds 30
    }
}

function Start-Hy2Relay($prof, [switch]$ForceRestart) {
    $json = Build-Hy2SingBoxConfigJson $prof 10895 0
    if ((-not $ForceRestart) -and
        ($null -ne $script:hy2Proc) -and
        (-not $script:hy2Proc.HasExited) -and
        ($script:hy2ActiveConfigJson -eq $json) -and
        (Test-PortListening 10895)) {
        return $script:hy2Proc
    }
    Stop-Hy2Relay
    Rotate-LogFile "$logDir\hy2.log" 1048576
    Rotate-LogFile "$logDir\hy2.err.log" 1048576
    Write-FileAtomicUtf8 $hy2Cfg $json -AdminOnlyAcl
    $p = Start-Process -FilePath $sbExe `
        -ArgumentList @("run", "-c", $hy2Cfg) `
        -WorkingDirectory $binDir `
        -WindowStyle Hidden `
        -RedirectStandardOutput "$logDir\hy2.log" `
        -RedirectStandardError "$logDir\hy2.err.log" `
        -PassThru
    if ($null -eq $p) {
        Write-DaemonLog "ERROR: Failed to launch Hysteria2 relay process."
        return $null
    }
    try { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal } catch {}
    $script:hy2Proc = $p
    Write-DaemonLog "Started Hysteria2 relay PID=$($p.Id) on 127.0.0.1:10895"
    $deadlineMono = (Get-MonoSec) + 5.0
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ($p.HasExited) {
            Write-DaemonLog "ERROR: Hysteria2 relay exited prematurely with code $($p.ExitCode)"
            try { $p.Dispose() } catch {}
            $script:hy2Proc = $null
            $script:hy2ActiveConfigJson = ""
            return $null
        }
        if (Test-PortListening 10895) {
            $script:hy2ActiveConfigJson = $json
            return $p
        }
        Start-Sleep -Milliseconds 60
    }
    Write-DaemonLog "WARNING: Timed out waiting for Hysteria2 relay 127.0.0.1:10895; stopping hung process."
    try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
    try { $p.Dispose() } catch {}
    $script:hy2Proc = $null
    $script:hy2ActiveConfigJson = ""
    return $null
}



function Resolve-Ipv4UdpDirect([string]$name, [string]$server, [int]$timeoutMs = 1200) {
    $ips = @()
    if ([string]::IsNullOrWhiteSpace($name) -or [string]::IsNullOrWhiteSpace($server)) { return $ips }
    $udp = $null
    try {
        $txHi = [byte](Get-Random -Minimum 1 -Maximum 255)
        $txLo = [byte](Get-Random -Minimum 1 -Maximum 255)
        $pkt = New-Object System.Collections.Generic.List[byte]
        $pkt.AddRange([byte[]]@($txHi,$txLo, 0x01,0x00, 0x00,0x01, 0x00,0x00, 0x00,0x00, 0x00,0x00))
        foreach ($lbl in $name.Split('.')) {
            if ([string]::IsNullOrEmpty($lbl)) { continue }
            $lb = [System.Text.Encoding]::ASCII.GetBytes($lbl)
            $pkt.Add([byte]$lb.Length)
            $pkt.AddRange($lb)
        }
        $pkt.AddRange([byte[]]@(0x00, 0x00,0x01, 0x00,0x01))
        $udp = New-Object System.Net.Sockets.UdpClient
        $udp.Client.ReceiveTimeout = $timeoutMs
        $udp.Client.SendTimeout = $timeoutMs
        [void]$udp.Send($pkt.ToArray(), $pkt.Count, $server, 53)
        $ep = New-Object System.Net.IPEndPoint([System.Net.IPAddress]::Any, 0)
        $resp = $udp.Receive([ref]$ep)
        if ($resp.Length -lt 12) { return $ips }
        if ($resp[0] -ne $txHi -or $resp[1] -ne $txLo) { return $ips }
        if (($resp[3] -band 0x0F) -ne 0) { return $ips }
        $ancount = ([int]$resp[6] -shl 8) -bor [int]$resp[7]
        $pos = 12
        while ($pos -lt $resp.Length -and $resp[$pos] -ne 0) {
            if (($resp[$pos] -band 0xC0) -eq 0xC0) { $pos += 2; break }
            $pos += [int]$resp[$pos] + 1
        }
        if ($pos -lt $resp.Length -and $resp[$pos] -eq 0) { $pos++ }
        $pos += 4
        for ($i = 0; $i -lt $ancount -and ($pos + 12) -le $resp.Length; $i++) {
            while ($pos -lt $resp.Length) {
                if (($resp[$pos] -band 0xC0) -eq 0xC0) {
                    $pos += 2
                    break
                } elseif ($resp[$pos] -eq 0) {
                    $pos++
                    break
                } else {
                    $pos += [int]$resp[$pos] + 1
                }
            }
            if (($pos + 10) -gt $resp.Length) { break }
            $rtype = ([int]$resp[$pos] -shl 8) -bor [int]$resp[$pos + 1]
            $rdlen = ([int]$resp[$pos + 8] -shl 8) -bor [int]$resp[$pos + 9]
            $pos += 10
            if ($rtype -eq 1 -and $rdlen -eq 4 -and ($pos + 4) -le $resp.Length) {
                $ips += "$($resp[$pos]).$($resp[$pos + 1]).$($resp[$pos + 2]).$($resp[$pos + 3])"
            }
            $pos += $rdlen
        }
    } catch {
    } finally {
        if ($null -ne $udp) { try { $udp.Close() } catch {} }
    }
    return $ips
}

function Prepare-SingBoxRuntimeConfig($plan) {
    Refresh-NetCache -Force
    try {
        $dnsIp = if ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($script:cachedLocalDns -notmatch '^(127\.|172\.20\.0\.)')) { $script:cachedLocalDns } else { "1.1.1.1" }
        $script:activeSingBoxLocalDns = $dnsIp
        $cacheDbPath = Escape-JsonAscii (Join-Path $logDir "sing-box-cache.db")

        if ([bool]$plan.full_vpn) {
            $excludeAddrs = New-Object System.Collections.Generic.List[string]
            foreach ($baseEx in @(
                "127.0.0.0/8",
                "10.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "169.254.0.0/16",
                "224.0.0.0/4",
                "255.255.255.255/32",
                "::1/128",
                "fc00::/7",
                "fe80::/10",
                "ff00::/8"
            )) {
                if (-not $excludeAddrs.Contains($baseEx)) { $excludeAddrs.Add($baseEx) }
            }
            if (($dnsIp -match '^\d{1,3}(\.\d{1,3}){3}$') -and ($dnsIp -ne "1.1.1.1")) {
                $dnsCidr = "$dnsIp/32"
                if (-not $excludeAddrs.Contains($dnsCidr)) { $excludeAddrs.Add($dnsCidr) }
            }

            $srvHosts = New-Object System.Collections.Generic.List[string]
            $srvDomains = New-Object System.Collections.Generic.List[string]
            $curProf = $null
            try { $curProf = Get-ActiveProfile } catch {}
            foreach ($candHost in @([string]$script:vpnServerHost, $(if ($curProf -and $curProf.host) { [string]$curProf.host } else { "" }))) {
                $ch = $candHost.Trim('[', ']')
                if (-not [string]::IsNullOrWhiteSpace($ch) -and (-not $srvHosts.Contains($ch))) {
                    $srvHosts.Add($ch)
                }
            }
            foreach ($sh in $srvHosts) {
                [System.Net.IPAddress]$shIp = $null
                if ([System.Net.IPAddress]::TryParse($sh, [ref]$shIp)) {
                    if ($sh -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($sh -notmatch '^(127\.|198\.18\.|172\.20\.0\.)')) {
                        $scidr = "$sh/32"
                        if (-not $excludeAddrs.Contains($scidr)) { $excludeAddrs.Add($scidr) }
                    }
                } else {
                    if (-not $srvDomains.Contains($sh)) { $srvDomains.Add($sh) }
                    $resolvedSrv = @()
                    try { $resolvedSrv = @(Resolve-Ipv4UdpDirect $sh $dnsIp 1500) } catch {}
                    if ($resolvedSrv.Count -eq 0) {
                        try {
                            $resolvedSrv = @([System.Net.Dns]::GetHostAddresses($sh) | Where-Object { $_.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork } | ForEach-Object { $_.IPAddressToString })
                        } catch {}
                    }
                    foreach ($rip in $resolvedSrv) {
                        if ($rip -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($rip -notmatch '^(127\.|198\.18\.|172\.20\.0\.)')) {
                            $rcidr = "$rip/32"
                            if (-not $excludeAddrs.Contains($rcidr)) { $excludeAddrs.Add($rcidr) }
                        }
                    }
                }
            }
            $excludeAddrsJson = Format-JsonStringArray $excludeAddrs.ToArray()

            $directDomainsClean = New-Object System.Collections.Generic.List[string]
            if ($script:aiBypassDomains) {
                foreach ($aiRaw in @($script:aiBypassDomains)) {
                    $aiStr = ([string]$aiRaw).Trim().TrimStart('.').ToLowerInvariant()
                    if (-not [string]::IsNullOrWhiteSpace($aiStr) -and (-not $directDomainsClean.Contains($aiStr))) {
                        $directDomainsClean.Add($aiStr)
                    }
                }
            }
            if ($script:state.custom_direct_domains) {
                foreach ($cdRaw in @($script:state.custom_direct_domains)) {
                    $cdStr = ([string]$cdRaw).Trim().TrimStart('.').ToLowerInvariant()
                    if (-not [string]::IsNullOrWhiteSpace($cdStr) -and (-not $directDomainsClean.Contains($cdStr))) {
                        $directDomainsClean.Add($cdStr)
                    }
                }
            }

            $fullDirectProcs = @("xray.exe", "sing-box.exe", "UnityMeshService.exe")
            if ($script:aiUnlockerProcessNames) {
                foreach ($agp in @($script:aiUnlockerProcessNames)) {
                    if ($fullDirectProcs -notcontains $agp) { $fullDirectProcs += $agp }
                }
            }
            $fullRouteRules = @(
                ('{{"process_name":{0},"outbound":"direct"}}' -f (Format-JsonStringArray $fullDirectProcs)),
                '{"port":53,"action":"hijack-dns"}',
                '{"ip_is_private":true,"outbound":"direct"}',
                '{"port":[80,443],"action":"sniff"}'
            )
            if ($directDomainsClean.Count -gt 0) {
                $fullRouteRules += ('{{"domain_suffix":{0},"outbound":"direct"}}' -f (Format-JsonStringArray $directDomainsClean.ToArray()))
            }

            $fullDnsRules = @(
                '{"query_type":["AAAA","HTTPS","SVCB"],"action":"predefined","rcode":"NOERROR"}'
            )
            if ($srvDomains.Count -gt 0) {
                $fullDnsRules += ('{{"domain":{0},"server":"dns-local"}}' -f (Format-JsonStringArray $srvDomains.ToArray()))
            }
            if ($directDomainsClean.Count -gt 0) {
                $fullDnsRules += ('{{"domain_suffix":{0},"server":"dns-local"}}' -f (Format-JsonStringArray $directDomainsClean.ToArray()))
            }
            if ([bool]$script:state.bypass_ru) {
                $fullDnsRules += '{"domain_suffix":[".ru",".su",".xn--p1ai"],"server":"dns-local"}'
            }

            $json = '{{"log":{{"level":"warn","timestamp":true}},"experimental":{{"cache_file":{{"enabled":true,"path":"{4}","store_fakeip":false}}}},"dns":{{"servers":[{{"tag":"dns-remote","type":"https","server":"1.1.1.1","server_port":443,"path":"/dns-query","detour":"proxy"}},{{"tag":"dns-local","type":"udp","server":"{0}","server_port":53}}],"rules":[{1}],"final":"dns-remote","independent_cache":true}},"inbounds":[{{"type":"tun","tag":"tun-in","interface_name":"unitymesh-discord","address":["172.20.0.1/30","fdfe:dcba:9876::1/126"],"mtu":1400,"auto_route":true,"strict_route":false,"endpoint_independent_nat":true,"udp_timeout":"5m","route_address":["0.0.0.0/1","128.0.0.0/1","::/1","8000::/1"],"route_exclude_address":{2},"stack":"system"}}],"outbounds":[{{"type":"socks","tag":"proxy","server":"127.0.0.1","server_port":10812}},{{"type":"direct","tag":"direct"}}],"route":{{"auto_detect_interface":true,"default_domain_resolver":"dns-local","final":"proxy","rules":[{3}]}}}}' -f `
                (Escape-JsonAscii $dnsIp),
                ($fullDnsRules -join ","),
                $excludeAddrsJson,
                ($fullRouteRules -join ","),
                $cacheDbPath

            Write-FileAtomicUtf8 $sbRuntimeCfg $json -AdminOnlyAcl
            Write-DaemonLog "Prepared sing-box runtime config (mode=full_vpn, dns-local=$dnsIp, excludes=$($excludeAddrs.Count), bypass_ru=$([bool]$script:state.bypass_ru))"
            return $sbRuntimeCfg
        }

        $domJson = Format-JsonStringArray $plan.domains

        $routeAddrs = @("172.20.0.2/32", "198.18.0.0/15")
        if ($plan.discord_on -or $plan.serein_on -or $plan.custom_discord_voice) {
            foreach ($c in $script:discordVoiceCidrs) {
                if ($routeAddrs -notcontains $c) { $routeAddrs += $c }
            }
        }
        if ($plan.telegram_on -or $plan.custom_telegram_cidrs) {
            foreach ($c in $script:telegramCidrs) {
                if ($routeAddrs -notcontains $c) { $routeAddrs += $c }
            }
            foreach ($c6 in $script:telegramIpv6Cidrs) {
                if ($routeAddrs -notcontains $c6) { $routeAddrs += $c6 }
            }
        }
        if ($plan.domains -contains "spotify.com") {
            if ($routeAddrs -notcontains "35.186.224.0/24") { $routeAddrs += "35.186.224.0/24" }
            if ($routeAddrs -notcontains "104.199.64.0/22") { $routeAddrs += "104.199.64.0/22" }
            $curSpNetKey = Get-CurrentNetworkKey
            $spCacheAge = (Get-MonoSec) - $script:cachedSpotifyIpsAtMono
            if (($script:cachedSpotifyIps.Count -gt 0) -and ($script:cachedSpotifyIpsNetKey -eq $curSpNetKey) -and ($spCacheAge -lt 300.0)) {
                foreach ($cachedCidr in @($script:cachedSpotifyIps)) {
                    if ($routeAddrs -notcontains $cachedCidr) { $routeAddrs += $cachedCidr }
                }
            } else {
                $spHosts = [string[]]@("ap.spotify.com", "apresolve.spotify.com", "api.spotify.com", "accounts.spotify.com", "login5.spotify.com", "spclient.wg.spotify.com")
                $spBatchIps = @([UnityMeshFastProber]::ResolveIpv4UdpBatch($spHosts, $dnsIp, 1200))
                $freshSp = New-Object System.Collections.Generic.List[string]
                foreach ($ipStr in $spBatchIps) {
                    $cidr = "$ipStr/32"
                    if ($ipStr -and (Test-SafeExtraCidr $cidr)) {
                        if ($freshSp -notcontains $cidr) { $freshSp.Add($cidr) }
                        if ($routeAddrs -notcontains $cidr) { $routeAddrs += $cidr }
                    }
                }
                if ($freshSp.Count -gt 0) {
                    $script:cachedSpotifyIps = $freshSp.ToArray()
                    $script:cachedSpotifyIpsAtMono = Get-MonoSec
                    $script:cachedSpotifyIpsNetKey = $curSpNetKey
                } else {
                    foreach ($cachedCidr in @($script:cachedSpotifyIps)) {
                        if ($routeAddrs -notcontains $cachedCidr) { $routeAddrs += $cachedCidr }
                    }
                }
            }
        }
        if ($plan.extra_cidrs -and $plan.extra_cidrs.Count -gt 0) {
            foreach ($ecidr in $plan.extra_cidrs) {
                if ((Test-SafeExtraCidr $ecidr) -and ($routeAddrs -notcontains $ecidr)) { $routeAddrs += $ecidr }
            }
        }
        $routeAddrsJson = Format-JsonStringArray $routeAddrs

        $splitDirectProcs = @("xray.exe", "sing-box.exe")
        if ($script:aiUnlockerProcessNames) {
            foreach ($agp in @($script:aiUnlockerProcessNames)) {
                if ($splitDirectProcs -notcontains $agp) { $splitDirectProcs += $agp }
            }
        }
        $aiSbDomains = @()
        if ($script:aiBypassDomains) {
            foreach ($aiRaw in @($script:aiBypassDomains)) {
                $aiStr = ([string]$aiRaw).Trim().TrimStart('.').ToLowerInvariant()
                if (-not [string]::IsNullOrWhiteSpace($aiStr) -and ($aiSbDomains -notcontains $aiStr)) {
                    $aiSbDomains += $aiStr
                }
            }
        }

        $routeRules = @()
        $routeRules += ('{{"process_name":{0},"outbound":"direct"}}' -f (Format-JsonStringArray $splitDirectProcs))
        $routeRules += '{"port":53,"action":"hijack-dns"}'
        $routeRules += '{"port":[80,443],"action":"sniff"}'
        if ($aiSbDomains.Count -gt 0) {
            $routeRules += ('{{"domain_suffix":{0},"outbound":"direct"}}' -f (Format-JsonStringArray $aiSbDomains))
        }
        if ($plan.cdn_proxy_domains -and $plan.cdn_proxy_domains.Count -gt 0) {
            $routeRules += ('{{"domain_suffix":{0},"outbound":"proxy"}}' -f (Format-JsonStringArray $plan.cdn_proxy_domains))
        }
        if ($plan.custom_domains -and $plan.custom_domains.Count -gt 0) {
            $routeRules += ('{{"domain_suffix":{0},"outbound":"proxy"}}' -f (Format-JsonStringArray $plan.custom_domains))
        }
        if ($plan.procs -and $plan.procs.Count -gt 0) {
            $routeRules += ('{{"process_name":{0},"outbound":"proxy"}}' -f (Format-JsonStringArray $plan.procs))
        }
        if ($plan.discord_on) {
            $routeRules += '{"process_path_regex":["(?i)\\\\Discord(PTB|Canary)?\\\\Update\\.exe$"],"outbound":"proxy"}'
        }

        $dnsRules = @()
        if ($aiSbDomains.Count -gt 0) {
            $dnsRules += ('{{"domain_suffix":{0},"server":"dns-local"}}' -f (Format-JsonStringArray $aiSbDomains))
        }
        if ($plan.domains.Count -gt 0) {
            $dnsRules += ('{{"domain_suffix":{0},"query_type":["A"],"server":"dns-fakeip"}}' -f $domJson)
            $dnsRules += ('{{"domain_suffix":{0},"query_type":["AAAA","HTTPS","SVCB"],"action":"predefined","rcode":"NOERROR"}}' -f $domJson)
        }
        if ([bool]$script:state.bypass_ru) {
            $dnsRules += '{"domain_suffix":[".ru",".su",".xn--p1ai"],"server":"dns-local"}'
        }

        $cacheDbPath = Escape-JsonAscii (Join-Path $logDir "sing-box-cache.db")
        $json = '{{"log":{{"level":"warn","timestamp":true}},"experimental":{{"cache_file":{{"enabled":true,"path":"{4}","store_fakeip":true}}}},"dns":{{"servers":[{{"tag":"dns-fakeip","type":"fakeip","inet4_range":"198.18.0.0/15"}},{{"tag":"dns-remote","type":"https","server":"1.1.1.1","server_port":443,"path":"/dns-query","detour":"proxy"}},{{"tag":"dns-local","type":"udp","server":"{0}","server_port":53}}],"rules":[{1}],"final":"dns-remote","independent_cache":true}},"inbounds":[{{"type":"tun","tag":"tun-in","interface_name":"unitymesh-discord","address":["172.20.0.1/30","fdfe:dcba:9876::1/126"],"mtu":1400,"auto_route":true,"strict_route":false,"endpoint_independent_nat":true,"udp_timeout":"5m","route_address":{2},"stack":"system"}}],"outbounds":[{{"type":"socks","tag":"proxy","server":"127.0.0.1","server_port":10812}},{{"type":"direct","tag":"direct"}}],"route":{{"auto_detect_interface":true,"default_domain_resolver":"dns-local","final":"direct","rules":[{3}]}}}}' -f `
            (Escape-JsonAscii $dnsIp),
            ($dnsRules -join ","),
            $routeAddrsJson,
            ($routeRules -join ","),
            $cacheDbPath

        Write-FileAtomicUtf8 $sbRuntimeCfg $json -AdminOnlyAcl
        Write-DaemonLog "Prepared sing-box runtime config (dns-local=$dnsIp, domains=$($plan.domains.Count), discord=$($plan.discord_on), serein=$($plan.serein_on), telegram=$($plan.telegram_on))"
        return $sbRuntimeCfg
    } catch {
        if ($plan.full_vpn -or (-not [bool]$script:state.bypass_ru)) {
            Write-DaemonLog "ERROR: Failed to build runtime sing-box config (aborting fallback to prevent mode/DNS mismatch): $_"
            return $null
        }
        Write-DaemonLog "WARNING: Failed to build runtime sing-box config, falling back to static sing-box.json: $_"
        return $sbCfg
    }
}
