$script:discordDomains = @(
    "discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media",
    "discord.co", "discord.app", "discord.design", "discord.dev", "discord.gift",
    "discord.gifts", "discord.new", "discord.store", "discord.tools", "discordcdn.com",
    "discordmerch.com", "discordpartygames.com", "discordactivities.com", "discord-activities.com",
    "discordsays.com", "discordsez.com", "discordstatus.com", "dis.gd",
    "discord-attachments-uploads-prd.storage.googleapis.com", "tenor.com"
)
$script:spotifyDomains = @("spotify.com", "scdn.co", "spotifycdn.com")
$script:robloxCdnDomains = @("rbxcdn.com")
$script:discordVoiceCidrs = @(
    "104.29.0.0/16", "162.159.128.0/17", "66.22.192.0/18", "138.128.136.0/21",
    "34.0.192.0/18", "34.1.192.0/18", "34.88.0.0/16", "34.90.0.0/15",
    "34.118.0.0/16", "34.141.128.0/17", "34.159.0.0/16", "35.204.0.0/16",
    "35.207.0.0/16", "35.213.128.0/18", "35.214.0.0/16", "35.215.0.0/16",
    "35.217.0.0/16", "35.219.0.0/16", "35.228.0.0/16"
)
$script:telegramDomains = @(
    "telegram.org", "t.me", "telegra.ph", "tdesktop.com", "telesco.pe", "telegram.me", "tg.dev"
)
$script:telegramCidrs = @(
    "91.108.56.0/22", "91.108.4.0/22", "91.108.8.0/22", "91.108.16.0/22", "91.108.12.0/22",
    "149.154.160.0/20", "91.105.192.0/23", "91.108.20.0/22", "185.76.151.0/24"
)
$script:telegramIpv6Cidrs = @(
    "2001:b28:f230::/44", "2001:67c:4e8::/48", "2a0a:f280::/32"
)
# Six browser AI services handled via external AI Unlocker (bypass UnityMeshVPN in both Split-VPN & Full VPN)
$script:aiBypassDomains = @(
    # Gemini
    "gemini.google.com", "gemini.google", "gemini.gstatic.com", "geminiweb-pa.clients6.google.com",
    "bard.google.com", "robinfrontend-pa.googleapis.com", "proactivebackend-pa.googleapis.com",
    # Google AI Studio
    "aistudio.google.com", "ai.studio", "makersuite.google.com", "alkalimakersuite-pa.clients6.google.com",
    "alkalimakersuite-pa.googleapis.com", "alkalicore-pa.clients6.google.com", "generativelanguage.googleapis.com", "ai.google.dev",
    # ChatGPT / OpenAI
    "chatgpt.com", "openai.com", "oaistatic.com", "oaiusercontent.com",
    "chatgpt.livekit.cloud", "openaimerge.com", "openai-api.arkoselabs.com", "chat.com", "sora.com", "oaistatsig.com",
    # Claude / Anthropic
    "claude.ai", "claude.com", "claude.app", "clau.de", "claude.site",
    "anthropic.com", "claudeusercontent.com", "claudemcpcontent.com",
    # NotebookLM
    "notebooklm.google.com", "notebooklm.google", "notebook.google.com", "notebook.google",
    "notebooklm-pa.googleapis.com", "notebooklm-pa.clients6.google.com",
    # Google Flow (+ Flow Music)
    "flow.google.com", "flow.google", "labs.google", "labs.google.com",
    "aisandbox-pa.googleapis.com", "aisandbox-pa.clients6.google.com", "aisandbox-pa-webchannel.clients6.google.com",
    "flowmusic.app", "flowmusic.google", "producer.ai"
)
$script:aiUnlockerProcessNames = @("ag_unlocker.exe", "AGUnlocker.exe", "ag_dns.exe", "AG_DNS.exe", "ag_launch.exe", "AGLaunch.exe")

function Test-IsAiBypassDomain([string]$hostName) {
    if ([string]::IsNullOrWhiteSpace($hostName)) { return $false }
    $h = $hostName.Trim().Trim('.').ToLowerInvariant()
    if ([string]::IsNullOrWhiteSpace($h)) { return $false }
    foreach ($d in $script:aiBypassDomains) {
        if ($h -eq $d -or $h.EndsWith("." + $d)) { return $true }
    }
    return $false
}

function Get-ChromiumProxyBypassList([string]$separator = ",") {
    $items = New-Object System.Collections.Generic.List[string]
    if ($separator -eq ";") {
        foreach ($b in @("localhost", "127.0.0.1", "127.0.0.0/8", "[::1]", "192.168.*", "10.*", "172.16.0.0/12", "<local>")) {
            $items.Add($b)
        }
    } else {
        foreach ($b in @("localhost", "127.0.0.1", "127.0.0.0/8", "[::1]", "192.168.0.0/16", "10.0.0.0/8", "172.16.0.0/12", "<local>")) {
            $items.Add($b)
        }
    }
    foreach ($d in $script:aiBypassDomains) {
        if (-not $items.Contains($d)) { $items.Add($d) }
        $wc = "*." + $d
        if (-not $items.Contains($wc)) { $items.Add($wc) }
    }
    return ($items.ToArray() -join $separator)
}

function Get-GeckoNoProxiesOn {
    $items = New-Object System.Collections.Generic.List[string]
    foreach ($b in @("localhost", "127.0.0.1", "127.0.0.0/8", "192.168.0.0/16", "10.0.0.0/8", "172.16.0.0/12")) {
        $items.Add($b)
    }
    foreach ($d in $script:aiBypassDomains) {
        if (-not $items.Contains($d)) { $items.Add($d) }
        $dotD = "." + $d
        if (-not $items.Contains($dotD)) { $items.Add($dotD) }
    }
    return ($items.ToArray() -join ", ")
}

function Get-DesiredChromiumProxyPolicy([int]$port, [bool]$fullVpn) {
    if ($fullVpn -or $port -le 0) { return "" }
    $bypass = Get-ChromiumProxyBypassList ","
    return '{"ProxyMode":"fixed_servers","ProxyServer":"socks5://127.0.0.1:' + $port + '","ProxyBypassList":"' + (Escape-JsonAscii $bypass) + '"}'
}

function Sync-PacBypassDomains {
    try {
        $list = New-Object System.Collections.Generic.List[string]
        foreach ($ad in @($script:aiBypassDomains)) {
            $s = ([string]$ad).Trim().Trim('.').ToLowerInvariant()
            if (-not [string]::IsNullOrWhiteSpace($s) -and (-not $list.Contains($s))) { $list.Add($s) }
        }
        if ($script:state -and $script:state.custom_direct_domains) {
            foreach ($cd in @($script:state.custom_direct_domains)) {
                $s = ([string]$cd).Trim().Trim('.').ToLowerInvariant()
                if (-not [string]::IsNullOrWhiteSpace($s) -and (-not $list.Contains($s))) { $list.Add($s) }
            }
        }
        [UnityMeshControlHttpServer]::UpdatePacBypassDomains($list.ToArray())
    } catch {}
}

function New-DefaultApps([bool]$discordEnabled) {
    return @(
        [ordered]@{
            id        = "spotify"
            name      = "Spotify"
            exe       = "Spotify.exe"
            mode      = "spotify"
            port      = 10811
            http_port = 0
            enabled   = $true
            builtin   = $true
            domains   = ""
        },
        [ordered]@{
            id        = "discord"
            name      = "Discord"
            exe       = "Discord.exe"
            mode      = "discord_tun"
            port      = 0
            http_port = 0
            enabled   = $discordEnabled
            builtin   = $true
            domains   = ""
        },
        [ordered]@{
            id        = "serein"
            name      = "Serein"
            exe       = "serein.exe"
            mode      = "serein_tun"
            port      = 10817
            http_port = 10818
            enabled   = $true
            builtin   = $true
            domains   = ""
        },
        [ordered]@{
            id        = "telegram"
            name      = "Telegram"
            exe       = "Telegram.exe"
            mode      = "telegram_tun"
            port      = 10815
            http_port = 10816
            enabled   = $true
            builtin   = $true
            domains   = ""
        }
    )
}

$script:subscriptions = New-Object System.Collections.ArrayList

$script:state = [ordered]@{
    autostart_vpn         = $true
    discord_tun_enabled   = $true
    bypass_ru             = $true
    full_vpn              = $false
    active_profile        = ""
    preferred_profile     = "auto"
    profile_epoch         = 3
    apps                  = (New-DefaultApps $true)
    ignored_exes          = @()
    custom_direct_domains = @()
    custom_proxy_domains  = @()
    network_profiles      = [ordered]@{}
}

function Escape-JsonAscii([string]$s) {
    if ($null -eq $s) { return "" }
    $sb = New-Object System.Text.StringBuilder
    foreach ($ch in $s.ToCharArray()) {
        $code = [int]$ch
        if ($ch -eq '"') { [void]$sb.Append('\"') }
        elseif ($ch -eq '\') { [void]$sb.Append('\\') }
        elseif ($ch -eq "`r") { [void]$sb.Append('\r') }
        elseif ($ch -eq "`n") { [void]$sb.Append('\n') }
        elseif ($ch -eq "`t") { [void]$sb.Append('\t') }
        elseif ($code -lt 32 -or $code -gt 126) { [void]$sb.AppendFormat("\u{0:x4}", $code) }
        else { [void]$sb.Append($ch) }
    }
    return $sb.ToString()
}

function Format-JsonStringArray([string[]]$items) {
    $parts = @()
    foreach ($it in $items) {
        $parts += ('"' + (Escape-JsonAscii $it) + '"')
    }
    return "[" + ($parts -join ",") + "]"
}

function Format-JsonStringMap($map) {
    if ($null -eq $map) { return "{}" }
    $parts = @()
    foreach ($k in $map.Keys) {
        $v = [string]$map[$k]
        $parts += ('"' + (Escape-JsonAscii ([string]$k)) + '":"' + (Escape-JsonAscii $v) + '"')
    }
    return "{" + ($parts -join ",") + "}"
}

function Format-AppsJson($appsList) {
    $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
    $parts = @()
    foreach ($a in $appsList) {
        $parts += ('{{"id":"{0}","name":"{1}","exe":"{2}","mode":"{3}","port":{4},"http_port":{5},"enabled":{6},"builtin":{7},"domains":"{8}","extra_cidrs":"{9}"}}' -f `
            (Escape-JsonAscii ([string]$a.id)),
            (Escape-JsonAscii ([string]$a.name)),
            (Escape-JsonAscii ([string]$a.exe)),
            (Escape-JsonAscii ([string]$a.mode)),
            ([int]$a.port),
            ([int]$a.http_port),
            (& $b ([bool]$a.enabled)),
            (& $b ([bool]$a.builtin)),
            (Escape-JsonAscii ([string]$a.domains)),
            (Escape-JsonAscii ([string]$a.extra_cidrs)))
    }
    return "[" + ($parts -join ",") + "]"
}

function Get-AppById([string]$id) {
    foreach ($a in $script:state.apps) {
        if ($a.id -eq $id) { return $a }
    }
    return $null
}

function Get-AllSubscriptionNodes {
    $all = New-Object System.Collections.ArrayList
    foreach ($sub in $script:subscriptions) {
        if ($null -eq $sub -or $null -eq $sub.nodes) { continue }
        foreach ($n in $sub.nodes) {
            if ($null -ne $n) { [void]$all.Add($n) }
        }
    }
    return @($all.ToArray())
}

function Get-ProfileById([string]$id) {
    if ([string]::IsNullOrWhiteSpace($id)) { return $null }
    foreach ($sub in $script:subscriptions) {
        if ($null -eq $sub -or $null -eq $sub.nodes) { continue }
        foreach ($n in $sub.nodes) {
            if ($n.id -eq $id) { return $n }
        }
    }
    return $null
}

function Get-SubscriptionById([string]$subId) {
    if ([string]::IsNullOrWhiteSpace($subId)) { return $null }
    foreach ($sub in $script:subscriptions) {
        if ($sub.id -eq $subId) { return $sub }
    }
    return $null
}

function Get-ActiveProfile {
    $curId = [string]$script:state.active_profile
    $found = Get-ProfileById $curId
    if ($null -ne $found) { return $found }
    $pref = [string]$script:state.preferred_profile
    if ($pref -and $pref.StartsWith("sub_auto_")) {
        $subObj = Get-SubscriptionById $pref.Substring(9)
        if ($subObj -and $subObj.nodes -and $subObj.nodes.Count -gt 0) {
            return $subObj.nodes[0]
        }
    }
    $all = @(Get-AllSubscriptionNodes)
    if ($all.Count -gt 0) { return $all[0] }
    return $null
}

function Switch-NextProfile([string]$reason) {
    $cur = Get-ActiveProfile
    if ($null -eq $cur) { return $null }
    if ($cur.is_sub -and $cur.sub_id) {
        $sub = Get-SubscriptionById $cur.sub_id
        if ($sub -and $sub.nodes.Count -gt 1) {
            $idx = 0
            for ($i = 0; $i -lt $sub.nodes.Count; $i++) {
                if ($sub.nodes[$i].id -eq $cur.id) {
                    $idx = ($i + 1) % $sub.nodes.Count
                    break
                }
            }
            $next = $sub.nodes[$idx]
            $script:state.active_profile = $next.id
            Save-State
            Write-DaemonLog "Switching subscription node ($($cur.id) -> $($next.id)): $reason"
            return $next
        }
    }
    $all = @(Get-AllSubscriptionNodes)
    if ($all.Count -gt 1) {
        $idx = 0
        for ($i = 0; $i -lt $all.Count; $i++) {
            if ($all[$i].id -eq $cur.id) {
                $idx = ($i + 1) % $all.Count
                break
            }
        }
        $next = $all[$idx]
        $script:state.active_profile = $next.id
        Save-State
        Write-DaemonLog "Switching VPN node ($($cur.id) -> $($next.id)): $reason"
        return $next
    }
    return $null
}

function ConvertFrom-SafeBase64([string]$b64) {
    if ([string]::IsNullOrWhiteSpace($b64)) { return "" }
    $clean = ($b64.Trim().TrimStart([char]0xFEFF) -replace '\s+', '').Replace('-', '+').Replace('_', '/')
    while (($clean.Length % 4) -ne 0) { $clean += "=" }
    try {
        return [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($clean))
    } catch {
        return ""
    }
}

function Parse-UriQueryMap([string]$qStr) {
    $map = @{}
    if ([string]::IsNullOrWhiteSpace($qStr)) { return $map }
    foreach ($pair in ($qStr -split '&')) {
        if ([string]::IsNullOrWhiteSpace($pair)) { continue }
        $kv = $pair -split '=', 2
        $kRaw = [string]$kv[0]
        try { $k = ([Uri]::UnescapeDataString($kRaw)).Trim().ToLowerInvariant() } catch { $k = $kRaw.Trim().ToLowerInvariant() }
        $v = ""
        if ($kv.Count -gt 1) {
            $vRaw = [string]$kv[1]
            try { $v = [Uri]::UnescapeDataString($vRaw) } catch { $v = $vRaw }
        }
        if ($k) { $map[$k] = $v }
    }
    return $map
}

function Test-IsRuNode([string]$name, [string]$hostStr) {
    $n = if ($name) { $name } else { "" }
    $h = if ($hostStr) { $hostStr.Trim().ToLowerInvariant() } else { "" }
    if ($h -match '\.(ru|su)$') { return $true }
    if ($n -match [char]0xD83C) {
        if ($n.Contains([char]::ConvertFromUtf32(0x1F1F7) + [char]::ConvertFromUtf32(0x1F1FA))) { return $true }
    }
    if ($n -match '(?i)(москва|moscow|питер|санкт-петербург|spb|россия|russia|\bрф\b|\bртк\b|beeline|билайн|мегафон|megafon|\bмтс\b|\bmts\b|теле2|yota|\bru\b)') {
        return $true
    }
    return $false
}

function Detect-NodeCountry([string]$name, [bool]$isRu) {
    if ($isRu) { return "RU" }
    $n = if ($name) { $name } else { "" }
    # Decode any UTF-16 Regional Indicator flag pair (U+1F1E6..U+1F1FF -> A..Z)
    for ($i = 0; $i -le ($n.Length - 4); $i++) {
        if ([int][char]$n[$i] -eq 0xD83C -and [int][char]$n[$i + 2] -eq 0xD83C) {
            $l1 = [int][char]$n[$i + 1]
            $l2 = [int][char]$n[$i + 3]
            if ($l1 -ge 0xDDE6 -and $l1 -le 0xDDFF -and $l2 -ge 0xDDE6 -and $l2 -le 0xDDFF) {
                $c1 = [char](65 + ($l1 - 0xDDE6))
                $c2 = [char](65 + ($l2 - 0xDDE6))
                return ($c1 + $c2)
            }
        }
    }
    if ($n -match '(?i)(нидерланд|netherland|amsterdam)') { return "NL" }
    if ($n -match '(?i)(герман|german|frankfurt)') { return "DE" }
    if ($n -match '(?i)(польш|poland|warsaw)') { return "PL" }
    if ($n -match '(?i)(финлянд|finland|helsinki)') { return "FI" }
    if ($n -match '(?i)(швец|sweden|stockholm)') { return "SE" }
    if ($n -match '(?i)(инди|india|bangalore|mumbai)') { return "IN" }
    if ($n -match '(?i)(франц|france|paris)') { return "FR" }
    if ($n -match '(?i)(великобр|london|britain|england)') { return "GB" }
    if ($n -match '(?i)(сша|usa|united states)') { return "US" }
    if ($n -match '(?i)(сингапур|singapore)') { return "SG" }
    if ($n -match '(?i)(турц|turkey|istanbul)') { return "TR" }
    if ($n -match '(?i)(казах|kazakh|almaty)') { return "KZ" }
    if ($n -match '(?i)(украин|ukraine)') { return "UA" }
    if ($n -match '(?i)(швейцар|switzerland|zurich)') { return "CH" }
    if ($n -match '(?i)(австр|austria|vienna)') { return "AT" }
    if ($n -match '(?i)(эстон|estonia|tallinn)') { return "EE" }
    if ($n -match '(?i)(латв|latvia|riga)') { return "LV" }
    if ($n -match '(?i)(литв|lithuania|vilnius)') { return "LT" }
    if ($n -match '(?i)(чех|czech|prague)') { return "CZ" }
    if ($n -match '(?i)(евро|euro)') { return "EU" }
    if ($n -match '(?-i)\b(NL|DE|PL|FI|SE|IN|FR|UK|GB|US|SG|TR|KZ|UA|CH|AT|EE|LV|LT|CZ|EU)\b') {
        $cc = $matches[1]
        if ($cc -eq "UK") { return "GB" }
        return $cc
    }
    return "WW"
}

function Get-NodeStableKey([string]$scheme, [string]$hostStr, [int]$port, [string]$cleanName) {
    $raw = "{0}|{1}|{2}|{3}" -f $scheme.ToLowerInvariant(), $hostStr.ToLowerInvariant(), $port, $cleanName
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($raw))
        return ([BitConverter]::ToString($bytes, 0, 6)).Replace("-", "").ToLowerInvariant()
    } finally {
        $sha.Dispose()
    }
}

function Test-IsBlockedNodeHost([string]$hostName) {
    if ([string]::IsNullOrWhiteSpace($hostName)) { return $true }
    $clean = $hostName.Trim().Trim('[', ']').TrimEnd('.').ToLowerInvariant()
    if ([string]::IsNullOrWhiteSpace($clean) -or $clean -eq "localhost") { return $true }
    [System.Net.IPAddress]$ip = $null
    if ([System.Net.IPAddress]::TryParse($clean, [ref]$ip)) {
        if ([System.Net.IPAddress]::IsLoopback($ip)) { return $true }
        if ($ip.Equals([System.Net.IPAddress]::Any) -or $ip.Equals([System.Net.IPAddress]::IPv6Any)) { return $true }
        if ($ip.IsIPv4MappedToIPv6) {
            $v4 = $ip.MapToIPv4()
            if ([System.Net.IPAddress]::IsLoopback($v4) -or $v4.Equals([System.Net.IPAddress]::Any)) { return $true }
        }
    }
    return $false
}

function Parse-SubscriptionUri([string]$uriLine, [string]$subId, [int]$idx) {
    if ([string]::IsNullOrWhiteSpace($uriLine)) { return $null }
    $line = $uriLine.Trim()
    if ($line -notmatch '^([a-zA-Z0-9+.-]+)://(.*)$') { return $null }
    $scheme = $matches[1].ToLowerInvariant()
    $body = $matches[2]
    if ($scheme -eq "hy2") { $scheme = "hysteria2" }
    if ($scheme -notin @("vless", "trojan", "hysteria2", "vmess", "ss")) { return $null }

    $remark = ""
    $hashIdx = $body.IndexOf('#')
    if ($hashIdx -ge 0) {
        $remarkRaw = $body.Substring($hashIdx + 1)
        $body = $body.Substring(0, $hashIdx)
        try { $remark = [Uri]::UnescapeDataString($remarkRaw).Trim() } catch { $remark = $remarkRaw.Trim() }
    }

    if ($remark -match ([char]::ConvertFromUtf32(0x2B07) + '|⬇️|↓')) { return $null }

    if ($scheme -eq "vmess" -and ($body -notmatch '@')) {
        $vmJsonRaw = ConvertFrom-SafeBase64 $body
        if ([string]::IsNullOrWhiteSpace($vmJsonRaw)) { return $null }
        try {
            $vm = $vmJsonRaw | ConvertFrom-Json
            $vmHost = ([string]$vm.add).Trim().Trim('[', ']')
            $vmPort = [int]$vm.port
            if ((Test-IsBlockedNodeHost $vmHost) -or $vmPort -le 0 -or $vmPort -gt 65535) { return $null }
            $nm = if (-not [string]::IsNullOrWhiteSpace([string]$vm.ps)) { [string]$vm.ps } elseif (-not [string]::IsNullOrWhiteSpace($remark)) { $remark } else { "$vmHost`:$vmPort" }
            $isRu = Test-IsRuNode $nm $vmHost
            $cCode = Detect-NodeCountry $nm $isRu
            $nKey = Get-NodeStableKey "vmess" $vmHost $vmPort $nm
            $vmNet = if ($vm.net) { ([string]$vm.net).ToLowerInvariant() } else { "tcp" }
            $vmTlsRaw = ""
            if ($vm.tls -is [bool]) {
                $vmTlsRaw = if ([bool]$vm.tls) { "tls" } else { "none" }
            } elseif ($null -ne $vm.tls) {
                $vmTlsRaw = ([string]$vm.tls).Trim().ToLowerInvariant()
                if ($vmTlsRaw -eq "true" -or $vmTlsRaw -eq "1") { $vmTlsRaw = "tls" }
                elseif ([string]::IsNullOrWhiteSpace($vmTlsRaw)) { $vmTlsRaw = "none" }
            } else {
                $vmTlsRaw = "none"
            }
            $vmInsec = ""
            if ($null -ne $vm.allowInsecure -and ([string]$vm.allowInsecure -in @("True", "true", "1"))) { $vmInsec = "1" }
            elseif ($null -ne $vm.'skip-cert-verify' -and ([string]$vm.'skip-cert-verify' -in @("True", "true", "1"))) { $vmInsec = "1" }
            $qMap = @{
                uuid          = [string]$vm.id
                aid           = $(if ($null -ne $vm.aid) { [int]$vm.aid } else { 0 })
                scy           = $(if ($vm.scy) { [string]$vm.scy } else { "auto" })
                type          = $vmNet
                security      = $vmTlsRaw
                path          = [string]$vm.path
                host          = [string]$vm.host
                sni           = $(if ($vm.sni) { [string]$vm.sni } else { [string]$vm.host })
                fp            = [string]$vm.fp
                alpn          = [string]$vm.alpn
                servicename   = $(if ($vmNet -eq "grpc") { [string]$vm.path } else { "" })
                mode          = $(if ($vmNet -eq "grpc") { [string]$vm.type } else { "" })
                allowinsecure = $vmInsec
            }
            return @{
                id       = ("sub_" + $subId + "_" + $nKey)
                key      = $nKey
                sub_id   = $subId
                name     = $nm
                label    = $nm
                scheme   = "vmess"
                network  = "sub_xray"
                host     = $vmHost
                port     = $vmPort
                country  = $cCode
                is_ru    = $isRu
                uri      = $line
                rtt_ms   = -1
                is_sub   = $true
                info     = $qMap
            }
        } catch {
            return $null
        }
    }

    if ($scheme -eq "ss") {
        $ssSplit = $body -split '\?', 2
        if ($ssSplit[0] -notmatch '@') {
            $ssMain = $ssSplit[0].TrimEnd('/')
            $decSs = ConvertFrom-SafeBase64 $ssMain
            if ($decSs) {
                $body = if ($ssSplit.Count -gt 1 -and $ssSplit[1]) { $decSs + "?" + $ssSplit[1] } else { $decSs }
            }
        }
    }

    $qSplit = $body -split '\?', 2
    $beforeQuery = $qSplit[0]
    $qStr = if ($qSplit.Count -gt 1 -and $null -ne $qSplit[1]) { $qSplit[1] } else { "" }
    if ($beforeQuery -notmatch '^(.+)@(\[[^\]]+\]|[^:/?#]+)(?::(\d+))?(?:/[^?#]*)?$') { return $null }
    $userRaw = $matches[1]
    $hostStr = $matches[2].Trim('[', ']')
    $portVal = 443
    if ($matches[3]) {
        if (-not [int]::TryParse($matches[3], [ref]$portVal)) { return $null }
    }

    if ((Test-IsBlockedNodeHost $hostStr) -or $portVal -le 0 -or $portVal -gt 65535) {
        return $null
    }

    $userDecoded = $userRaw
    try { $userDecoded = [Uri]::UnescapeDataString($userRaw) } catch {}
    $qMap = Parse-UriQueryMap $qStr

    if ($scheme -eq "ss" -and ($userDecoded -notmatch ':')) {
        $ssAuth = ConvertFrom-SafeBase64 $userDecoded
        if ($ssAuth -match ':') { $userDecoded = $ssAuth }
    }

    $nm = if (-not [string]::IsNullOrWhiteSpace($remark)) { $remark } else { "$hostStr`:$portVal" }
    $isRu = Test-IsRuNode $nm $hostStr
    $cCode = Detect-NodeCountry $nm $isRu
    $nKey = Get-NodeStableKey $scheme $hostStr $portVal $nm

    $infoObj = @{
        user  = $userDecoded
        host  = $hostStr
        port  = $portVal
        query = $qMap
    }
    $netKind = if ($scheme -eq "hysteria2") { "hy2_udp" } else { "sub_xray" }

    return @{
        id       = ("sub_" + $subId + "_" + $nKey)
        key      = $nKey
        sub_id   = $subId
        name     = $nm
        label    = $nm
        scheme   = $scheme
        network  = $netKind
        host     = $hostStr
        port     = $portVal
        country  = $cCode
        is_ru    = $isRu
        uri      = $line
        rtt_ms   = -1
        is_sub   = $true
        sni      = $(if ($qMap["sni"]) { $qMap["sni"] } else { $hostStr })
        info     = $infoObj
    }
}

function Rebuild-SubscriptionNodes($sub, $oldRttByKey) {
    $exclSet = @{}
    foreach ($ek in @($sub.excluded_keys)) {
        if (-not [string]::IsNullOrWhiteSpace([string]$ek)) {
            $exclSet[([string]$ek).Trim()] = $true
        }
    }
    $nodesList = New-Object System.Collections.ArrayList
    $seenKeys = @{}
    $idx = 0
    foreach ($u in @($sub.raw_uris)) {
        $parsed = $null
        try {
            $parsed = Parse-SubscriptionUri ([string]$u) ([string]$sub.id) $idx
        } catch {
            $parsed = $null
        }
        $idx++
        if ($null -eq $parsed) { continue }
        if ($seenKeys.ContainsKey($parsed.key)) { continue }
        $seenKeys[$parsed.key] = $true
        if ($exclSet.ContainsKey($parsed.key)) { continue }
        if ($null -ne $oldRttByKey -and $oldRttByKey.ContainsKey($parsed.key)) {
            $parsed.rtt_ms = [int]$oldRttByKey[$parsed.key]
        }
        [void]$nodesList.Add($parsed)
    }
    $sub.nodes = $nodesList
}

function Fetch-SubscriptionPayload([string]$url) {
    if ([string]::IsNullOrWhiteSpace($url)) { return $null }
    $cleanUrl = $url.Trim()
    if ($cleanUrl -notmatch '^https?://') { return $null }
    try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch {}

    $attempts = @("")
    if (Test-PortListening 10813) { $attempts = @("", "http://127.0.0.1:10813") }

    $rawBody = ""
    $profTitle = ""
    foreach ($px in $attempts) {
        $resp = $null
        $sr = $null
        try {
            $req = [System.Net.HttpWebRequest]::Create($cleanUrl)
            $req.Method = "GET"
            $req.UserAgent = "v2rayN/6.45"
            $req.Timeout = 15000
            $req.ReadWriteTimeout = 15000
            if ($px) {
                $req.Proxy = New-Object System.Net.WebProxy($px)
            } else {
                $req.Proxy = $null
            }
            $resp = $req.GetResponse()
            $hdrTitle = $resp.Headers["profile-title"]
            if (-not [string]::IsNullOrWhiteSpace($hdrTitle)) {
                $ht = $hdrTitle.Trim()
                if ($ht -match '^base64:(.+)$') {
                    $decTitle = ConvertFrom-SafeBase64 $matches[1]
                    if ($decTitle) { $profTitle = $decTitle.Trim() }
                } else {
                    $profTitle = $ht
                }
            }
            $sr = New-Object System.IO.StreamReader($resp.GetResponseStream(), [System.Text.Encoding]::UTF8)
            $rawBody = $sr.ReadToEnd()
            if (-not [string]::IsNullOrWhiteSpace($rawBody)) { break }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
            $rawBody = ""
        } finally {
            if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
            if ($null -ne $resp) { try { $resp.Close() } catch {} }
        }
    }

    if ([string]::IsNullOrWhiteSpace($rawBody)) { return $null }
    $trimmed = $rawBody.Trim().TrimStart([char]0xFEFF)
    $textContent = $trimmed
    if ($trimmed -notmatch '^(vless|trojan|hysteria2|hy2|vmess|ss)://') {
        $decoded = ConvertFrom-SafeBase64 $trimmed
        if (-not [string]::IsNullOrWhiteSpace($decoded)) {
            $textContent = $decoded.TrimStart([char]0xFEFF)
        }
    }

    $uris = New-Object System.Collections.ArrayList
    foreach ($ln in ($textContent -split "`r?`n")) {
        $t = $ln.Trim().TrimStart([char]0xFEFF)
        if ($t -match '^(vless|trojan|hysteria2|hy2|vmess|ss)://') {
            [void]$uris.Add($t)
        }
    }
    return @{
        title = $profTitle
        uris  = $uris.ToArray()
    }
}

function Load-Subscriptions {
    $script:subscriptions = New-Object System.Collections.ArrayList
    try {
        $raw = Read-TextWithBackupFallback $subsPath -ValidateJson
        if ([string]::IsNullOrWhiteSpace($raw)) { return }
        $parsed = $raw | ConvertFrom-Json
        if ($null -eq $parsed -or $null -eq $parsed.subscriptions) { return }
        foreach ($item in @($parsed.subscriptions)) {
            $sid = ([string]$item.id).Trim()
            if ([string]::IsNullOrWhiteSpace($sid)) { continue }
            $excl = New-Object System.Collections.ArrayList
            foreach ($ek in @($item.excluded_keys)) {
                if (-not [string]::IsNullOrWhiteSpace([string]$ek)) {
                    [void]$excl.Add(([string]$ek).Trim())
                }
            }
            $rawUris = New-Object System.Collections.ArrayList
            foreach ($ru in @($item.raw_uris)) {
                if (-not [string]::IsNullOrWhiteSpace([string]$ru)) {
                    [void]$rawUris.Add(([string]$ru).Trim())
                }
            }
            $subObj = @{
                id            = $sid
                name          = $(if ($item.name) { [string]$item.name } else { "Подписка" })
                url           = [string]$item.url
                updated_at    = [string]$item.updated_at
                excluded_keys = $excl
                raw_uris      = $rawUris
                nodes         = (New-Object System.Collections.ArrayList)
            }
            Rebuild-SubscriptionNodes $subObj $null
            [void]$script:subscriptions.Add($subObj)
        }
    } catch {
        Write-DaemonLog "WARNING: Failed loading subscriptions.json: $_"
    }
}

function Save-Subscriptions {
    try {
        $arr = New-Object System.Collections.ArrayList
        foreach ($sub in $script:subscriptions) {
            [void]$arr.Add([ordered]@{
                id            = [string]$sub.id
                name          = [string]$sub.name
                url           = [string]$sub.url
                updated_at    = [string]$sub.updated_at
                excluded_keys = @($sub.excluded_keys)
                raw_uris      = @($sub.raw_uris)
            })
        }
        $payloadObj = [ordered]@{
            subscriptions = $arr.ToArray()
        }
        $json = $payloadObj | ConvertTo-Json -Depth 8 -Compress
        Write-FileAtomicUtf8 $subsPath $json -KeepBackup -AdminOnlyAcl
    } catch {
        Write-DaemonLog "ERROR saving subscriptions.json: $_"
    }
}

function Get-MaskedUrl([string]$url) {
    if ([string]::IsNullOrWhiteSpace($url)) { return "" }
    try {
        $u = New-Object System.Uri($url)
        return "{0}://{1}/***" -f $u.Scheme, $u.Host
    } catch {
        return "https://***/"
    }
}

function Get-SubscriptionsJson {
    $subArr = New-Object System.Collections.ArrayList
    foreach ($sub in $script:subscriptions) {
        $nodeArr = New-Object System.Collections.ArrayList
        foreach ($n in $sub.nodes) {
            [void]$nodeArr.Add([ordered]@{
                id      = [string]$n.id
                key     = [string]$n.key
                name    = [string]$n.name
                scheme  = [string]$n.scheme
                host    = [string]$n.host
                port    = [int]$n.port
                country = [string]$n.country
                is_ru   = [bool]$n.is_ru
                rtt_ms  = [int]$n.rtt_ms
            })
        }
        [void]$subArr.Add([ordered]@{
            id             = [string]$sub.id
            name           = [string]$sub.name
            url_masked     = (Get-MaskedUrl ([string]$sub.url))
            updated_at     = [string]$sub.updated_at
            excluded_count = [int]$sub.excluded_keys.Count
            total_count    = [int]($sub.nodes.Count + $sub.excluded_keys.Count)
            nodes          = $nodeArr.ToArray()
        })
    }
    return ([ordered]@{ subscriptions = $subArr.ToArray() } | ConvertTo-Json -Depth 8 -Compress)
}

function Save-State {
    try {
        $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
        $disc = Get-AppById "discord"
        if ($disc) { $script:state.discord_tun_enabled = [bool]$disc.enabled }
        $prof = Get-ActiveProfile
        $actProfId = if ($null -ne $prof) { [string]$prof.id } else { "" }
        $script:state.active_profile = $actProfId
        $prefProf = if ([string]::IsNullOrWhiteSpace([string]$script:state.preferred_profile)) { "auto" } else { [string]$script:state.preferred_profile }
        $ignoredArr = if ($script:state.ignored_exes) { [string[]]@($script:state.ignored_exes) } else { [string[]]@() }
        $custDirectArr = if ($script:state.custom_direct_domains) { [string[]]@($script:state.custom_direct_domains) } else { [string[]]@() }
        $custProxyArr = if ($script:state.custom_proxy_domains) { [string[]]@($script:state.custom_proxy_domains) } else { [string[]]@() }
        $netProfJson = Format-JsonStringMap $script:state.network_profiles
        $profEpoch = if ($script:state.profile_epoch) { [int]$script:state.profile_epoch } else { 3 }
        $json = '{{"autostart_vpn":{0},"discord_tun_enabled":{1},"bypass_ru":{2},"full_vpn":{11},"active_profile":"{3}","preferred_profile":"{4}","profile_epoch":{10},"apps":{5},"ignored_exes":{6},"custom_direct_domains":{7},"custom_proxy_domains":{8},"network_profiles":{9}}}' -f `
            (& $b ([bool]$script:state.autostart_vpn)),
            (& $b ([bool]$script:state.discord_tun_enabled)),
            (& $b ([bool]$script:state.bypass_ru)),
            (Escape-JsonAscii $actProfId),
            (Escape-JsonAscii $prefProf),
            (Format-AppsJson $script:state.apps),
            (Format-JsonStringArray $ignoredArr),
            (Format-JsonStringArray $custDirectArr),
            (Format-JsonStringArray $custProxyArr),
            $netProfJson,
            $profEpoch,
            (& $b ([bool]$script:state.full_vpn))
        Write-FileAtomicUtf8 $statePath $json -KeepBackup
    } catch {
        Write-DaemonLog "ERROR: Failed to save state.json: $_"
    }
}



function Load-State {
    $needsSave = $false
    $discFlag = $true
    $script:state.bypass_ru = $true
    $script:state.full_vpn = $false
    $allSubNodesInit = @(Get-AllSubscriptionNodes)
    $script:state.active_profile = if ($allSubNodesInit.Count -gt 0) { [string]$allSubNodesInit[0].id } else { "" }
    $script:state.preferred_profile = "auto"
    $script:state.profile_epoch = 3
    $script:state.ignored_exes = @()
    $script:state.custom_direct_domains = @()
    $script:state.custom_proxy_domains = @()
    $script:state.network_profiles = [ordered]@{}
    $rawState = Read-TextWithBackupFallback $statePath -ValidateJson
    if (-not [string]::IsNullOrWhiteSpace($rawState)) {
        try {
            $obj = $rawState | ConvertFrom-Json
            if ($null -ne $obj.autostart_vpn) { $script:state.autostart_vpn = [bool]$obj.autostart_vpn }
            if ($null -ne $obj.discord_tun_enabled) {
                $script:state.discord_tun_enabled = [bool]$obj.discord_tun_enabled
                $discFlag = [bool]$obj.discord_tun_enabled
            }
            if ($null -ne $obj.bypass_ru) {
                $script:state.bypass_ru = [bool]$obj.bypass_ru
            } else {
                $needsSave = $true
            }
            if ($null -ne $obj.full_vpn) {
                $script:state.full_vpn = [bool]$obj.full_vpn
            }
            $loadedEpoch = if ($null -ne $obj.profile_epoch) { [int]$obj.profile_epoch } else { 0 }
            $migratingEpoch = ($loadedEpoch -lt 3)
            $script:state.profile_epoch = 3
            if ($migratingEpoch) { $needsSave = $true }
            if ($null -ne $obj.preferred_profile -and -not [string]::IsNullOrWhiteSpace([string]$obj.preferred_profile)) {
                $candPref = ([string]$obj.preferred_profile).Trim()
                if ($candPref -eq "auto") {
                    $script:state.preferred_profile = "auto"
                } elseif ($candPref.StartsWith("sub_auto_") -and $null -ne (Get-SubscriptionById $candPref.Substring(9))) {
                    $script:state.preferred_profile = $candPref
                } else {
                    $foundPref = Get-ProfileById $candPref
                    if ($null -ne $foundPref) {
                        $script:state.preferred_profile = $candPref
                        $script:state.active_profile = $candPref
                    } else {
                        $script:state.preferred_profile = "auto"
                        $needsSave = $true
                    }
                }
            } else {
                $needsSave = $true
            }
            if ($null -ne $obj.active_profile -and -not [string]::IsNullOrWhiteSpace([string]$obj.active_profile)) {
                $candProf = ([string]$obj.active_profile).Trim()
                $foundActive = Get-ProfileById $candProf
                if ($null -ne $foundActive) {
                    if ($script:state.preferred_profile -eq "auto" -or $script:state.preferred_profile.StartsWith("sub_auto_")) {
                        $script:state.active_profile = $candProf
                    }
                } else {
                    $needsSave = $true
                }
            } else {
                if ($script:state.active_profile) { $needsSave = $true }
            }
            if ($null -ne $obj.ai_proxy_enabled) {
                $needsSave = $true
            }
            if ($null -ne $obj.ignored_exes) {
                $ign = @()
                foreach ($ix in @($obj.ignored_exes)) {
                    if (-not [string]::IsNullOrWhiteSpace([string]$ix)) {
                        $normIx = ([string]$ix).Trim().ToLowerInvariant()
                        if ($ign -notcontains $normIx) { $ign += $normIx }
                    }
                }
                $script:state.ignored_exes = $ign
            }
            if ($null -ne $obj.custom_direct_domains) {
                $script:state.custom_direct_domains = @(Parse-DomainInput $obj.custom_direct_domains)
            }
            if ($null -ne $obj.custom_proxy_domains) {
                $script:state.custom_proxy_domains = @(Parse-DomainInput $obj.custom_proxy_domains)
            }
            if ($null -ne $obj.network_profiles) {
                $loadedNetProfs = [ordered]@{}
                foreach ($prop in $obj.network_profiles.PSObject.Properties) {
                    $nk = ([string]$prop.Name).Trim()
                    $nv = ([string]$prop.Value).Trim()
                    if ([string]::IsNullOrWhiteSpace($nk) -or [string]::IsNullOrWhiteSpace($nv)) { $needsSave = $true; continue }
                    if ($null -ne (Get-ProfileById $nv)) {
                        $loadedNetProfs[$nk] = $nv
                        if ($loadedNetProfs.Count -ge 20) { break }
                    } else {
                        $needsSave = $true
                    }
                }
                $script:state.network_profiles = $loadedNetProfs
            }
            if ($null -ne $obj.apps) {
                $loaded = @()
                foreach ($item in @($obj.apps)) {
                    if ($null -eq $item -or [string]::IsNullOrWhiteSpace($item.id)) { continue }
                    $loaded += [ordered]@{
                        id          = [string]$item.id
                        name        = [string]$item.name
                        exe         = [string]$item.exe
                        mode        = if ($item.mode) { [string]$item.mode } else { "proxy_env" }
                        port        = if ($null -ne $item.port) { [int]$item.port } else { 0 }
                        http_port   = if ($null -ne $item.http_port) { [int]$item.http_port } else { 0 }
                        enabled     = if ($null -ne $item.enabled) { [bool]$item.enabled } else { $true }
                        builtin     = if ($null -ne $item.builtin) { [bool]$item.builtin } else { $false }
                        domains     = if ($null -ne $item.domains) { [string]$item.domains } else { "" }
                        extra_cidrs = if ($null -ne $item.extra_cidrs) { [string]$item.extra_cidrs } else { "" }
                    }
                }
                # Ensure ONLY installed built-ins exist in canonical order
                $final = @(Get-InstalledBuiltinApps $discFlag $loaded)
                if ($loaded.Count -ne $final.Count) {
                    $needsSave = $true
                } else {
                    foreach ($fItem in $final) {
                        $m = $loaded | Where-Object { $_.id -eq $fItem.id } | Select-Object -First 1
                        if (-not $m -or ([int]$m.port -ne [int]$fItem.port) -or ([int]$m.http_port -ne [int]$fItem.http_port)) {
                            $needsSave = $true
                            break
                        }
                    }
                }
                foreach ($custom in $loaded) {
                    $cLeaf = [System.IO.Path]::GetFileName([string]$custom.exe).ToLowerInvariant()
                    if (-not $custom.builtin -and ($custom.id -notin @("spotify", "discord", "serein", "telegram")) -and ($cLeaf -notin @("telegram.exe", "discord.exe", "serein.exe", "spotify.exe"))) {
                        $final += $custom
                    }
                }
                $script:state.apps = $final
            } else {
                $script:state.apps = @(Get-InstalledBuiltinApps $discFlag $null)
                $needsSave = $true
            }
        } catch {
            Write-DaemonLog "WARNING: Failed to parse state.json, using defaults: $_"
            $script:state.apps = @(Get-InstalledBuiltinApps $true $null)
            $needsSave = $true
        }
    } else {
        $script:state.apps = @(Get-InstalledBuiltinApps $true $null)
        $needsSave = $true
    }
    if ($needsSave) { Save-State }
}
