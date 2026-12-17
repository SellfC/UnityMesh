function Get-AllExistingShortcutTargets {
    $targets = @()
    $seen = @{}
    try {
        $wsh = New-Object -ComObject WScript.Shell
        foreach ($dir in (Get-ShortcutDirs)) {
            if (-not (Test-Path -LiteralPath $dir)) { continue }
            Get-ChildItem -LiteralPath $dir -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                try {
                    $sc = $wsh.CreateShortcut($_.FullName)
                    $t = [string]$sc.TargetPath
                    if (-not [string]::IsNullOrWhiteSpace($t)) {
                        $t = $t.Trim().Trim('"')
                        if ($t -match '(?i)\\UnityMeshVPN\.exe$' -and ([string]$sc.Arguments -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"')) {
                            $t = $Matches[1].Trim().Trim('"')
                        }
                        if ($t -match '\.exe$' -and (Test-Path -LiteralPath $t -PathType Leaf)) {
                            $low = $t.ToLowerInvariant()
                            if (-not $seen.ContainsKey($low)) {
                                $seen[$low] = $true
                                $targets += $t
                            }
                        }
                    }
                } catch {}
            }
        }
    } catch {}
    return $targets
}

function Get-InstalledUninstallHints {
    $hints = @()
    $seen = @{}
    $regPaths = @(
        "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"
    )
    Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object {
        $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$'
    } | ForEach-Object {
        $regPaths += (Join-Path $_.PSPath "Software\Microsoft\Windows\CurrentVersion\Uninstall\*")
    }
    foreach ($rp in $regPaths) {
        try {
            Get-ItemProperty -Path $rp -ErrorAction SilentlyContinue | ForEach-Object {
                foreach ($cand in @([string]$_.DisplayIcon, [string]$_.InstallLocation)) {
                    if ([string]::IsNullOrWhiteSpace($cand)) { continue }
                    $clean = ($cand -replace ',\d+$', '').Trim().Trim('"')
                    if ($clean -match '(?i)(spotify|discord|serein|telegram|ayugram|kotatogram|unigram)') {
                        if ($clean -match '\.exe$' -and (Test-Path -LiteralPath $clean -PathType Leaf)) {
                            $low = $clean.ToLowerInvariant()
                            if (-not $seen.ContainsKey($low)) {
                                $seen[$low] = $true
                                $hints += $clean
                            }
                        } elseif (Test-Path -LiteralPath $clean -PathType Container) {
                            $low = $clean.ToLowerInvariant()
                            if (-not $seen.ContainsKey($low)) {
                                $seen[$low] = $true
                                $hints += $clean
                            }
                        }
                    }
                }
            }
        } catch {}
    }
    return $hints
}

function Sync-SpotifyPrefs {
    try {
        Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            $u = $_.FullName
            $prefPaths = @("$u\AppData\Roaming\Spotify\prefs")
            Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object {
                $prefPaths += $_.FullName
            }
            foreach ($spPrefs in $prefPaths) {
                $spDir = Split-Path -Parent $spPrefs
                if (-not (Test-Path -LiteralPath $spDir)) { continue }
                $lines = if (Test-Path -LiteralPath $spPrefs) { Get-Content -Path $spPrefs -Encoding UTF8 -ErrorAction SilentlyContinue } else { @() }
                if ($null -eq $lines) { $lines = @() }
                $hasAddr = ($lines -contains 'network.proxy.addr="127.0.0.1:10811@socks5"')
                $hasMode = ($lines -contains 'network.proxy.mode=4')
                if ($hasAddr -and $hasMode) { continue }
                $kept = @($lines | Where-Object { $_ -notmatch '^network\.proxy\.(addr|mode|type)=' })
                $kept += 'network.proxy.addr="127.0.0.1:10811@socks5"'
                $kept += 'network.proxy.mode=4'
                [System.IO.File]::WriteAllLines($spPrefs, [string[]]$kept, $utf8NoBom)
                Write-DaemonLog "Synced Spotify proxy prefs -> :10811 ($spPrefs)"
            }
        }
    } catch {}
}

function Remove-SpotifyProxyPrefs {
    try {
        Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            $u = $_.FullName
            $prefPaths = @("$u\AppData\Roaming\Spotify\prefs")
            Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object {
                $prefPaths += $_.FullName
            }
            foreach ($spPrefs in $prefPaths) {
                if (-not (Test-Path -LiteralPath $spPrefs)) { continue }
                $lines = Get-Content -LiteralPath $spPrefs -Encoding UTF8 -ErrorAction SilentlyContinue
                if ($null -eq $lines -or $lines.Count -eq 0) { continue }
                $kept = @($lines | Where-Object { $_ -notmatch '^network\.proxy\.(mode|addr|type)=.*(10808|10811)' -and $_ -notmatch '^network\.proxy\.mode=4$' })
                if ($kept.Count -ne $lines.Count) {
                    [System.IO.File]::WriteAllLines($spPrefs, [string[]]$kept, $utf8NoBom)
                    Write-DaemonLog "Cleaned Spotify proxy prefs: $spPrefs"
                }
            }
        }
    } catch {}
}

function Test-BuiltinAppInstalled([string]$appId, [string[]]$shortcutTargets, [string[]]$uninstallHints) {
    $userDirs = @(Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
    switch ($appId) {
        "spotify" {
            if (Get-Process -Name "Spotify" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                if (Test-Path -LiteralPath "$u\AppData\Roaming\Spotify\Spotify.exe") { return $true }
                if (Test-Path -LiteralPath "$u\AppData\Local\Microsoft\WindowsApps\Spotify.exe") { return $true }
                if (Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*" -ErrorAction SilentlyContinue | Select-Object -First 1) { return $true }
            }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\Spotify\.exe$') { return $true }
            }
            foreach ($h in $uninstallHints) {
                if ($h -match '(?i)\\Spotify(\.exe)?$') { return $true }
            }
            return $false
        }
        "discord" {
            if (Get-Process -Name "Discord", "DiscordPTB", "DiscordCanary" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                foreach ($sub in @("Discord", "DiscordPTB", "DiscordCanary")) {
                    $dir = "$u\AppData\Local\$sub"
                    if ((Test-Path -LiteralPath $dir) -and -not (Test-Path -LiteralPath "$dir\.dead")) {
                        $exe = Get-ChildItem "$dir\app-*\Discord*.exe" -File -ErrorAction SilentlyContinue | Select-Object -First 1
                        if ($exe) { return $true }
                    }
                }
            }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\Discord(PTB|Canary)?\.exe$') {
                    $pDir = Split-Path -Parent $t
                    $gpDir = if ($pDir) { Split-Path -Parent $pDir } else { "" }
                    if (-not ($gpDir -and (Test-Path -LiteralPath "$gpDir\.dead"))) {
                        return $true
                    }
                }
            }
            return $false
        }
        "serein" {
            if (Get-Process -Name "serein" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                if (Test-Path -LiteralPath "$u\AppData\Local\Programs\Serein\serein.exe") { return $true }
            }
            if ($env:ProgramFiles -and (Test-Path -LiteralPath "$env:ProgramFiles\Serein\serein.exe")) { return $true }
            if (${env:ProgramFiles(x86)} -and (Test-Path -LiteralPath "${env:ProgramFiles(x86)}\Serein\serein.exe")) { return $true }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\serein\.exe$') { return $true }
            }
            foreach ($h in $uninstallHints) {
                if ($h -match '(?i)\\serein(\.exe)?$') { return $true }
            }
            return $false
        }
        "telegram" {
            if (Get-Process -Name "Telegram", "AyuGram", "Kotatogram", "Unigram" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                if (Test-Path -LiteralPath "$u\AppData\Roaming\Telegram Desktop\Telegram.exe") { return $true }
                if (Test-Path -LiteralPath "$u\AppData\Local\Programs\Telegram Desktop\Telegram.exe") { return $true }
                if (Test-Path -LiteralPath "$u\AppData\Local\Microsoft\WindowsApps\Telegram.exe") { return $true }
                if (Get-ChildItem "$u\AppData\Local\Packages\TelegramMessengerLLP.TelegramDesktop_*" -ErrorAction SilentlyContinue | Select-Object -First 1) { return $true }
            }
            if ($env:ProgramFiles -and (Test-Path -LiteralPath "$env:ProgramFiles\Telegram Desktop\Telegram.exe")) { return $true }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\(Telegram|AyuGram|Kotatogram|Unigram)\.exe$') { return $true }
            }
            foreach ($h in $uninstallHints) {
                if ($h -match '(?i)\\Telegram Desktop\\?(Telegram\.exe)?$' -or $h -match '(?i)\\(AyuGram|Kotatogram|Unigram)\.exe$') { return $true }
            }
            return $false
        }
    }
    return $true
}

function Get-InstalledBuiltinApps([bool]$discFlag, $existingApps) {
    $scTargets = @(Get-AllExistingShortcutTargets)
    $unHints   = @(Get-InstalledUninstallHints)
    $defaults  = New-DefaultApps $discFlag
    $res = @()
    foreach ($def in $defaults) {
        $match = $null
        if ($existingApps) {
            $match = $existingApps | Where-Object { $_.id -eq $def.id } | Select-Object -First 1
        }
        $explicitExists = ($null -ne $match -and -not [string]::IsNullOrWhiteSpace([string]$match.exe) -and ([string]$match.exe -match '[\\/]') -and (Test-Path -LiteralPath ([string]$match.exe) -PathType Leaf))
        if ($explicitExists -or (Test-BuiltinAppInstalled $def.id $scTargets $unHints)) {
            if ($match) {
                $def.enabled = [bool]$match.enabled
                if ($explicitExists) { $def.exe = [string]$match.exe }
            }
            if ($def.id -eq "discord") { $script:state.discord_tun_enabled = [bool]$def.enabled }
            $res += $def
        }
    }
    return $res
}

function Sync-StartupApprovedState {
    $disabledInSa = $false
    Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object {
        $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$'
    } | ForEach-Object {
        $saPath = Join-Path $_.PSPath "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
        if (Test-Path $saPath) {
            $prop = Get-ItemProperty -Path $saPath -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
            if ($prop -and ($prop.UnityMeshVPN -is [byte[]]) -and $prop.UnityMeshVPN.Length -gt 0) {
                if (([int]$prop.UnityMeshVPN[0] % 2) -eq 1) {
                    $disabledInSa = $true
                }
            }
        }
    }
    if ($disabledInSa -and $script:state.autostart_vpn) {
        $script:state.autostart_vpn = $false
        Save-State
        Write-DaemonLog "Detected UnityMeshVPN disabled in Windows StartupApproved; set autostart_vpn=false."
    }
}

$script:managedPolicyKeys = @(
    "HKLM:\SOFTWARE\Policies\Microsoft\Edge",
    "HKLM:\SOFTWARE\Policies\Google\Chrome",
    "HKLM:\SOFTWARE\Policies\BraveSoftware\Brave",
    "HKLM:\SOFTWARE\Policies\Vivaldi",
    "HKLM:\SOFTWARE\Policies\Chromium"
)

function Extract-ExeFromCommand([string]$cmd) {
    if ([string]::IsNullOrWhiteSpace($cmd)) { return "" }
    $t = $cmd.Trim()
    if ($t -match '^"([^"]+?\.exe)"') { return $Matches[1] }
    if ($t -match '^([^\s"]+?\.exe)\b') { return $Matches[1] }
    return ""
}

function Resolve-BrowserSpec([string]$exePath, [string]$fallbackName = "") {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $null }
    $clean = $exePath.Trim().Trim('"')
    if ($clean -match '(?i)(\\Tor Browser\\|iexplore\.exe$|msedgewebview2\.exe$)') { return $null }
    $leaf = [System.IO.Path]::GetFileName($clean).ToLowerInvariant()
    $low = $clean.ToLowerInvariant()

    if ($leaf -eq "zen.exe") {
        return @{ key="zen"; name="Zen Browser"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="zen\Profiles" }
    }
    if ($leaf -eq "msedge.exe") {
        return @{ key="msedge"; name="Microsoft Edge"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Microsoft\Edge"; gecko_rel="" }
    }
    if ($leaf -eq "chrome.exe" -and ($low -like "*\google\chrome*" -or $low -eq "chrome.exe")) {
        return @{ key="chrome"; name="Google Chrome"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Google\Chrome"; gecko_rel="" }
    }
    if ($leaf -eq "brave.exe") {
        return @{ key="brave"; name="Brave Browser"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\BraveSoftware\Brave"; gecko_rel="" }
    }
    if ($leaf -eq "vivaldi.exe") {
        return @{ key="vivaldi"; name="Vivaldi"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Vivaldi"; gecko_rel="" }
    }
    if ($leaf -eq "chromium.exe" -or $leaf -eq "thorium.exe" -or ($leaf -eq "chrome.exe" -and $low -like "*\chromium*")) {
        $disp = if ($leaf -eq "thorium.exe") { "Thorium" } else { "Chromium" }
        return @{ key="chromium"; name=$disp; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Chromium"; gecko_rel="" }
    }
    if ($leaf -eq "firefox.exe") {
        return @{ key="firefox"; name="Mozilla Firefox"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="Mozilla\Firefox\Profiles" }
    }
    if ($leaf -eq "librewolf.exe") {
        return @{ key="librewolf"; name="LibreWolf"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="librewolf\Profiles" }
    }
    if ($leaf -eq "waterfox.exe") {
        return @{ key="waterfox"; name="Waterfox"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="Waterfox\Profiles" }
    }
    if ($leaf -eq "floorp.exe") {
        return @{ key="floorp"; name="Floorp"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="Floorp\Profiles" }
    }
    if (($leaf -eq "opera.exe" -or $leaf -eq "launcher.exe") -and $low -like "*\opera gx*") {
        $dir = [System.IO.Path]::GetDirectoryName($clean)
        $lnch = if ($dir) { Join-Path $dir "launcher.exe" } else { "" }
        $canon = if ($lnch -and (Test-Path $lnch)) { $lnch } else { $clean }
        return @{ key="operagx"; name="Opera GX"; exe=$canon; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if (($leaf -eq "opera.exe" -or $leaf -eq "launcher.exe") -and $low -like "*\opera*") {
        $dir = [System.IO.Path]::GetDirectoryName($clean)
        $lnch = if ($dir) { Join-Path $dir "launcher.exe" } else { "" }
        $canon = if ($lnch -and (Test-Path $lnch)) { $lnch } else { $clean }
        return @{ key="opera"; name="Opera"; exe=$canon; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if ($leaf -eq "browser.exe" -and $low -like "*\yandexbrowser*") {
        return @{ key="yandex"; name="Yandex Browser"; exe=$clean; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if ($leaf -eq "arc.exe") {
        return @{ key="arc"; name="Arc"; exe=$clean; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if (-not [string]::IsNullOrWhiteSpace($fallbackName)) {
        return @{ key=$low; name=$fallbackName.Trim(); exe=$clean; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    return $null
}

function Discover-InstalledBrowsers {
    $found = @()
    $seenKeys = @{}

    # 1. StartMenuInternet (HKLM, WOW6432Node, and per-user SID hives)
    $regRoots = @(
        "HKLM:\SOFTWARE\Clients\StartMenuInternet",
        "HKLM:\SOFTWARE\WOW6432Node\Clients\StartMenuInternet"
    )
    Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object {
        $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$'
    } | ForEach-Object {
        $regRoots += (Join-Path $_.PSPath "Software\Clients\StartMenuInternet")
    }

    foreach ($root in $regRoots) {
        if (-not (Test-Path $root)) { continue }
        Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
            $dispName = [string](Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue).'(default)'
            $cmdPath = Join-Path $_.PSPath "shell\open\command"
            if (Test-Path $cmdPath) {
                $rawCmd = [string](Get-ItemProperty $cmdPath -ErrorAction SilentlyContinue).'(default)'
                $exe = Extract-ExeFromCommand $rawCmd
                if ($exe -and (Test-Path $exe)) {
                    $spec = Resolve-BrowserSpec $exe $dispName
                    if ($spec -and -not $seenKeys.ContainsKey($spec.key)) {
                        $seenKeys[$spec.key] = $true
                        $found += $spec
                    }
                }
            }
        }
    }

    # 2. Common per-machine and per-user install paths
    $candRel = @(
        "Microsoft\Edge\Application\msedge.exe",
        "Google\Chrome\Application\chrome.exe",
        "BraveSoftware\Brave-Browser\Application\brave.exe",
        "Vivaldi\Application\vivaldi.exe",
        "Chromium\Application\chrome.exe",
        "Thorium\Application\thorium.exe",
        "Mozilla Firefox\firefox.exe",
        "LibreWolf\librewolf.exe",
        "Waterfox\waterfox.exe",
        "Ablaze Floorp\floorp.exe",
        "Zen Browser\zen.exe",
        "Programs\Opera GX\launcher.exe",
        "Programs\Opera GX\opera.exe",
        "Programs\Opera\launcher.exe",
        "Programs\Opera\opera.exe",
        "Opera GX\launcher.exe",
        "Opera\launcher.exe",
        "Yandex\YandexBrowser\Application\browser.exe",
        "Programs\Vivaldi\Application\vivaldi.exe"
    )
    $roots = @()
    if ($env:ProgramFiles) { $roots += $env:ProgramFiles }
    if (${env:ProgramFiles(x86)}) { $roots += ${env:ProgramFiles(x86)} }
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        $roots += "$u\AppData\Local"
        $roots += "$u\AppData\Roaming"
    }

    foreach ($r in $roots) {
        foreach ($rel in $candRel) {
            $p = Join-Path $r $rel
            if (Test-Path $p) {
                $spec = Resolve-BrowserSpec $p ""
                if ($spec -and -not $seenKeys.ContainsKey($spec.key)) {
                    $seenKeys[$spec.key] = $true
                    $found += $spec
                }
            }
        }
    }

    return $found
}

function Get-ShortcutDirs {
    $dirs = @(
        "C:\Users\Public\Desktop",
        "C:\ProgramData\Microsoft\Windows\Start Menu\Programs"
    )
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        $dirs += "$u\Desktop"
        $dirs += "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"
        $dirs += "$u\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
    }
    return $dirs
}

function Test-SafeLocalAppExe([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $false }
    $clean = $exePath.Trim().Trim('"')
    if ($clean.StartsWith("\\") -or $clean.StartsWith("//")) { return $false }
    if ($clean -notmatch '^[A-Za-z]:\\') { return $false }
    if ($clean.EndsWith("\")) { return $false }
    try {
        $clean = [System.IO.Path]::GetFullPath($clean)
    } catch {
        return $false
    }
    if ($clean -notmatch '^[A-Za-z]:\\' -or $clean.EndsWith("\")) { return $false }
    $low = $clean.ToLowerInvariant()
    $winRoot = ([string]$env:SystemRoot).TrimEnd('\').ToLowerInvariant() + "\"
    $baseRoot = $base.TrimEnd('\').ToLowerInvariant() + "\"
    if ($low.StartsWith($winRoot) -or $low.StartsWith($baseRoot)) { return $false }
    return $true
}

function Test-IsChromiumApp([string]$exePath) {
    if (-not (Test-SafeLocalAppExe $exePath)) { return $false }
    try {
        $dir = [System.IO.Path]::GetDirectoryName($exePath.Trim().Trim('"'))
        if ([string]::IsNullOrWhiteSpace($dir) -or -not (Test-Path -LiteralPath $dir)) { return $false }
        foreach ($marker in @("chrome_elf.dll", "icudtl.dat", "resources.pak", "v8_context_snapshot.bin", "chrome_100_percent.pak")) {
            if (Test-Path -LiteralPath (Join-Path $dir $marker)) { return $true }
        }
    } catch {}
    return $false
}

$script:exePresetScanCache = @{}

function Scan-ExeForEcosystemDomains([string]$exePath) {
    $fs = $null
    try {
        if (-not (Test-SafeLocalAppExe $exePath)) { return $null }
        $clean = $exePath.Trim().Trim('"')
        if (-not (Test-Path -LiteralPath $clean -PathType Leaf)) { return $null }
        $fi = Get-Item -LiteralPath $clean -ErrorAction Stop
        if ($fi.Length -le 0 -or $fi.Length -gt 157286400) { return $null }
        $cacheKey = "{0}|{1}|{2}" -f $clean.ToLowerInvariant(), $fi.Length, $fi.LastWriteTimeUtc.Ticks
        if ($script:exePresetScanCache.ContainsKey($cacheKey)) {
            $cached = $script:exePresetScanCache[$cacheKey]
            if ($null -ne $cached -and $cached._none) { return $null }
            return $cached
        }

        $fs = [System.IO.File]::Open($clean, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $chunkSize = 65536
        $overlap = 256
        $buf = New-Object byte[] ($chunkSize + $overlap)
        $tailLen = 0
        $totalRead = 0L
        $maxScan = 33554432L
        $hit = $null

        while ($totalRead -lt $maxScan) {
            $n = $fs.Read($buf, $tailLen, $chunkSize)
            if ($n -le 0) { break }
            $totalLen = $tailLen + $n
            $totalRead += $n
            $txt = [System.Text.Encoding]::ASCII.GetString($buf, 0, $totalLen)

            if ($txt.IndexOf("api.spotify.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("apresolve.spotify.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("i.scdn.co", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, lrclib.net"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("gateway.discord.gg", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("discordapp.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = ($script:discordDomains -join ", "); is_discord_fork = $true; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("api.openai.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("chatgpt.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("api.anthropic.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("claude.ai", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "claude.ai, anthropic.com"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("api.twitch.tv", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("jtvnw.net", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("api.tidal.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "tidal.com, tidalhifi.com"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("api.soundcloud.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "soundcloud.com, sndcdn.com"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }
            if ($txt.IndexOf("api.deezer.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hit = @{ domains = "deezer.com, dzcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }; break
            }

            if ($totalLen -ge $overlap) {
                [System.Buffer]::BlockCopy($buf, $totalLen - $overlap, $buf, 0, $overlap)
                $tailLen = $overlap
            } else {
                $tailLen = $totalLen
            }
        }
        if ($script:exePresetScanCache.Count -gt 64) { $script:exePresetScanCache.Clear() }
        if ($null -ne $hit) {
            $script:exePresetScanCache[$cacheKey] = $hit
            return $hit
        }
        $script:exePresetScanCache[$cacheKey] = @{ _none = $true }
    } catch {
    } finally {
        if ($null -ne $fs) { try { $fs.Dispose() } catch {} }
    }
    return $null
}

function Test-IsJetBrainsIde([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $false }
    $leaf = [System.IO.Path]::GetFileName($exePath.Trim().Trim('"')).ToLowerInvariant()
    return ($leaf -match '^(studio64|studio|idea64|idea|pycharm64|pycharm|webstorm64|webstorm|rider64|rider|clion64|clion|goland64|goland|phpstorm64|phpstorm|datagrip64|datagrip|rubymine64|rubymine)\.exe$')
}

$script:antigravityCoreDomains = @(
    "daily-cloudcode-pa.googleapis.com",
    "cloudcode-pa.googleapis.com",
    "generativelanguage.googleapis.com",
    "aicode.googleapis.com",
    "antigravity.google",
    "antigravity-unleash.goog",
    "codeassist.google.com",
    "ide-pa.googleapis.com",
    "oauth2.googleapis.com",
    "play.googleapis.com"
)

function Resolve-CustomAppPreset([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $null }
    if ($null -ne (Resolve-BrowserSpec $exePath "")) { return $null }
    $leaf = [System.IO.Path]::GetFileName($exePath.Trim().Trim('"')).ToLowerInvariant()
    switch -Regex ($leaf) {
        '^(studio64|studio)\.exe$' {
            return @{ domains = "dl.google.com, dl-ssl.google.com, android.com, developer.android.com, services.gradle.org, plugins.gradle.org, repo.maven.apache.org, repo1.maven.org, jcenter.bintray.com, jitpack.io, jetbrains.com, jb.gg, jetbrains.ai, generativelanguage.googleapis.com, firebaseml.googleapis.com, androidstudio-pa.googleapis.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(idea64|idea|pycharm64|pycharm|webstorm64|webstorm|rider64|rider|clion64|clion|goland64|goland|phpstorm64|phpstorm|datagrip64|datagrip|rubymine64|rubymine)\.exe$' {
            return @{ domains = "jetbrains.com, jb.gg, jetbrains.ai, api.jetbrains.ai, repo.maven.apache.org, services.gradle.org, plugins.gradle.org, github.com, api.github.com, raw.githubusercontent.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(vesktop|equibop|legcord|armcord|dorion)\.exe$|discord|serein' {
            return @{ domains = ($script:discordDomains -join ", "); is_discord_fork = $true; is_telegram_fork = $false }
        }
        '^spotube\.exe$' {
            return @{ domains = "spotify.com, scdn.co, spotifycdn.com, youtube.com, googlevideo.com, ytimg.com, music.youtube.com, googleapis.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        'spoti' {
            return @{ domains = "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, spotifast.rocks, lrclib.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(youtubemusic|youtube music|ytmdesktop.*)\.exe$' {
            return @{ domains = "youtube.com, music.youtube.com, googlevideo.com, ytimg.com, googleusercontent.com, googleapis.com, ggpht.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(cider|applemusic)\.exe$' {
            return @{ domains = "apple.com, mzstatic.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^tidal\.exe$' {
            return @{ domains = "tidal.com, tidalhifi.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^deezer\.exe$' {
            return @{ domains = "deezer.com, dzcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^soundcloud\.exe$' {
            return @{ domains = "soundcloud.com, sndcdn.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^nuclear\.exe$' {
            return @{ domains = "youtube.com, googlevideo.com, ytimg.com, soundcloud.com, bandcamp.com, last.fm"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(ayugram|kotatogram|unigram|64gram|materialgram)\.exe$' {
            return @{ domains = ($script:telegramDomains -join ", "); is_discord_fork = $false; is_telegram_fork = $true }
        }
        '^chatgpt\.exe$' {
            return @{ domains = "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^claude\.exe$' {
            return @{ domains = "claude.ai, anthropic.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^notion\.exe$' {
            return @{ domains = "notion.so, notion.site, notion-static.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^twitch\.exe$' {
            return @{ domains = "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^slack\.exe$' {
            return @{ domains = "slack.com, slack-edge.com, slack-imgs.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^whatsapp\.exe$' {
            return @{ domains = "whatsapp.com, whatsapp.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^cursor\.exe$' {
            return @{ domains = "cursor.sh, cursor.com, openai.com, anthropic.com, googleapis.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^antigravity\.exe$' {
            return @{ domains = ($script:antigravityCoreDomains -join ", "); is_discord_fork = $false; is_telegram_fork = $false }
        }
    }
    return (Scan-ExeForEcosystemDomains $exePath)
}

function Update-ProxyEnvShortcuts([string]$exePath, [int]$port, [int]$httpPort, [bool]$enable) {
    try {
        $cleanExe = $exePath.Trim().Trim('"')
        if ([string]::IsNullOrWhiteSpace($cleanExe)) { return }
        $guiExe = "$base\UnityMeshVPN.exe"
        if ($enable -and -not (Test-Path -LiteralPath $guiExe)) { return }
        $wsh = New-Object -ComObject WScript.Shell
        $appDir = [System.IO.Path]::GetDirectoryName($cleanExe)

        foreach ($dir in (Get-ShortcutDirs)) {
            if (-not (Test-Path -LiteralPath $dir)) { continue }
            Get-ChildItem -LiteralPath $dir -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                try {
                    $sc = $wsh.CreateShortcut($_.FullName)
                    if ([string]::IsNullOrWhiteSpace($sc.TargetPath)) { continue }
                    $curTarget = $sc.TargetPath.Trim().Trim('"')
                    $curArgs = [string]$sc.Arguments

                    if ($enable) {
                        $isDirectMatch = [string]::Equals($curTarget, $cleanExe, [System.StringComparison]::OrdinalIgnoreCase)
                        $isWrappedMatch = ($curTarget -match '(?i)\\UnityMeshVPN\.exe$' -and $curArgs -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"(?:\s+(.*))?$' -and [string]::Equals($Matches[1], $cleanExe, [System.StringComparison]::OrdinalIgnoreCase))
                        if (-not $isDirectMatch -and -not $isWrappedMatch) { continue }

                        $origArgs = if ($isWrappedMatch) {
                            if ($Matches.Count -ge 3 -and $Matches[2]) { $Matches[2].Trim() } else { "" }
                        } else {
                            $curArgs.Trim()
                        }
                        $desiredArgs = "--launch-proxy $port $httpPort `"$cleanExe`""
                        if (-not [string]::IsNullOrWhiteSpace($origArgs)) { $desiredArgs += " $origArgs" }

                        if (-not [string]::Equals($curTarget, $guiExe, [System.StringComparison]::OrdinalIgnoreCase) -or $curArgs -ne $desiredArgs) {
                            $sc.TargetPath = $guiExe
                            $sc.Arguments = $desiredArgs
                            if (-not [string]::IsNullOrWhiteSpace($appDir)) { $sc.WorkingDirectory = $appDir }
                            if (Test-Path -LiteralPath $cleanExe) { $sc.IconLocation = "$cleanExe,0" }
                            $sc.Save()
                            Write-DaemonLog "Wrapped shortcut with proxy launcher: $($_.FullName)"
                        }
                    } else {
                        if ($curTarget -match '(?i)\\UnityMeshVPN\.exe$' -and $curArgs -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"(?:\s+(.*))?$') {
                            $wrappedTarget = $Matches[1].Trim().Trim('"')
                            if ([string]::Equals($wrappedTarget, $cleanExe, [System.StringComparison]::OrdinalIgnoreCase)) {
                                $origArgs = if ($Matches.Count -ge 3 -and $Matches[2]) { $Matches[2].Trim() } else { "" }
                                $sc.TargetPath = $wrappedTarget
                                $sc.Arguments = $origArgs
                                $wDir = [System.IO.Path]::GetDirectoryName($wrappedTarget)
                                if (-not [string]::IsNullOrWhiteSpace($wDir)) { $sc.WorkingDirectory = $wDir }
                                if (Test-Path -LiteralPath $wrappedTarget) { $sc.IconLocation = "$wrappedTarget,0" }
                                $sc.Save()
                                Write-DaemonLog "Restored shortcut from proxy launcher: $($_.FullName)"
                            }
                        }
                    }
                } catch {}
            }
        }
    } catch {
        Write-DaemonLog "WARNING: Proxy shortcut update error for ${exePath}: $_"
    }
}

function Update-BrowserShortcuts([string]$exePath, [int]$port, [bool]$enable) {
    try {
        $targetDir = [System.IO.Path]::GetDirectoryName($exePath)
        if ([string]::IsNullOrWhiteSpace($targetDir)) { return }
        $specTarget = Resolve-BrowserSpec $exePath ""
        $targetLeaf = [System.IO.Path]::GetFileName($exePath)
        $wsh = New-Object -ComObject WScript.Shell
        # Use local loopback PAC URL (~115 chars) instead of inline --proxy-bypass-list (~1650 chars)
        # because Windows WScript.Shell / IShellLinkW silently truncates .lnk Arguments at 1023 chars.
        $flagArgs = "--proxy-pac-url=`"http://127.0.0.1:10810/pac/$port.pac`" --force-webrtc-ip-handling-policy=disable_non_proxied_udp"

        foreach ($dir in (Get-ShortcutDirs)) {
            if (-not (Test-Path $dir)) { continue }
            Get-ChildItem -Path $dir -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                try {
                    $sc = $wsh.CreateShortcut($_.FullName)
                    if ([string]::IsNullOrWhiteSpace($sc.TargetPath)) { continue }
                    $scDir = [System.IO.Path]::GetDirectoryName($sc.TargetPath)
                    if (-not [string]::Equals($scDir, $targetDir, [System.StringComparison]::OrdinalIgnoreCase)) { continue }
                    if ($specTarget) {
                        $scSpec = Resolve-BrowserSpec $sc.TargetPath ""
                        if (-not $scSpec -or $scSpec.key -ne $specTarget.key) { continue }
                    } else {
                        $scLeaf = [System.IO.Path]::GetFileName($sc.TargetPath)
                        if (-not [string]::Equals($scLeaf, $targetLeaf, [System.StringComparison]::OrdinalIgnoreCase)) { continue }
                    }
                    $oldArgs = [string]$sc.Arguments
                    $cleaned = [regex]::Replace($oldArgs, '--proxy-pac-url="http://127\.0\.0\.1:10810/pac/[^"]*"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-server="socks5://127\.0\.0\.1:108\d\d"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-bypass-list="[^"]*(?:"|$)\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--force-webrtc-ip-handling-policy=\S+\s*', '')
                    $cleaned = $cleaned.Trim()
                    $newArgs = if ($enable) {
                        if ($cleaned) { "$cleaned $flagArgs" } else { $flagArgs }
                    } else {
                        $cleaned
                    }
                    if ($newArgs -ne $oldArgs) {
                        $sc.Arguments = $newArgs
                        $sc.Save()
                        Write-DaemonLog "Updated shortcut ($enable): $($_.FullName)"
                    }
                } catch {}
            }
        }
    } catch {
        Write-DaemonLog "WARNING: Shortcut update error for ${exePath}: $_"
    }
}

function Clean-GeckoPrefsJs([string]$profDir) {
    try {
        $prefsJs = Join-Path $profDir "prefs.js"
        if (-not (Test-Path -LiteralPath $prefsJs -PathType Leaf)) { return }
        $raw = [System.IO.File]::ReadAllText($prefsJs, $utf8NoBom)
        if ([string]::IsNullOrEmpty($raw)) { return }
        if (($raw -notmatch 'network\.proxy\.socks",\s*"127\.0\.0\.1"') -or ($raw -notmatch 'network\.proxy\.socks_port",\s*108\d\d')) {
            return
        }
        $lines = Get-Content -LiteralPath $prefsJs -Encoding UTF8 -ErrorAction SilentlyContinue
        if ($null -eq $lines) { return }
        $kept = @($lines | Where-Object {
            $_ -notmatch '^user_pref\("network\.proxy\.(type|socks|socks_port|socks_version|socks_remote_dns|no_proxies_on)"' -and
            $_ -notmatch '^user_pref\("media\.peerconnection\.ice\.(default_address_only|no_host|proxy_only_if_behind_proxy)"' -and
            $_ -notmatch '^user_pref\("network\.trr\.mode"'
        })
        if ($kept.Count -ne $lines.Count) {
            [System.IO.File]::WriteAllLines($prefsJs, [string[]]$kept, $utf8NoBom)
            Write-DaemonLog "Cleaned UnityMeshVPN lines from Gecko prefs.js: $prefsJs"
        }
    } catch {}
}

function Update-GeckoProfiles([string]$geckoRel, [int]$port, [bool]$enable, [bool]$isZenBuiltin, [switch]$ResetToSystem) {
    if ([string]::IsNullOrWhiteSpace($geckoRel)) { return }
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $profRoot = Join-Path $_.FullName ("AppData\Roaming\" + $geckoRel)
        if (-not (Test-Path $profRoot)) { return }
        Get-ChildItem -Path $profRoot -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $profDir = $_.FullName
                $userJs = Join-Path $profDir "user.js"
                $existing = if (Test-Path $userJs) { Get-Content -Path $userJs -Raw -Encoding UTF8 -ErrorAction SilentlyContinue } else { "" }
                if ($null -eq $existing) { $existing = "" }
                $cleaned = [regex]::Replace($existing, '(?s)\r?\n?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---\r?\n?', "`r`n")
                $cleaned = $cleaned.Trim("`r", "`n")
                if ($enable -and $port -gt 0) {
                    $prefix = if (-not [string]::IsNullOrEmpty($cleaned)) { $cleaned + "`r`n" } else { "" }
                    $noProxiesOn = Get-GeckoNoProxiesOn
                    $block =
                        "// --- UnityMeshVPN Start ---`r`n" +
                        "user_pref(`"network.proxy.type`", 1);`r`n" +
                        "user_pref(`"network.proxy.socks`", `"127.0.0.1`");`r`n" +
                        "user_pref(`"network.proxy.socks_port`", $port);`r`n" +
                        "user_pref(`"network.proxy.socks_version`", 5);`r`n" +
                        "user_pref(`"network.proxy.socks_remote_dns`", true);`r`n" +
                        "user_pref(`"network.proxy.no_proxies_on`", `"$noProxiesOn`");`r`n" +
                        "user_pref(`"media.peerconnection.ice.default_address_only`", true);`r`n" +
                        "user_pref(`"media.peerconnection.ice.no_host`", true);`r`n" +
                        "user_pref(`"media.peerconnection.ice.proxy_only_if_behind_proxy`", true);`r`n" +
                        "user_pref(`"network.trr.mode`", 5);`r`n" +
                        "// --- UnityMeshVPN End ---`r`n"
                    $targetContent = $prefix + $block
                    if ($targetContent -ne $existing) {
                        [System.IO.File]::WriteAllText($userJs, $targetContent, $utf8NoBom)
                        Write-DaemonLog "Configured Gecko user.js (port=$port): $userJs"
                    }
                } else {
                    Clean-GeckoPrefsJs $profDir
                    if (Test-Path $userJs) {
                        if ([string]::IsNullOrWhiteSpace($cleaned)) {
                            Remove-Item -Path $userJs -Force -ErrorAction SilentlyContinue
                            Write-DaemonLog "Removed UnityMeshVPN Gecko user.js: $userJs"
                        } elseif ($cleaned -ne $existing.Trim("`r", "`n") -or $existing.Contains("// --- UnityMeshVPN Start ---")) {
                            [System.IO.File]::WriteAllText($userJs, ($cleaned + "`r`n"), $utf8NoBom)
                            Write-DaemonLog "Cleaned UnityMeshVPN block from Gecko user.js: $userJs"
                        }
                    }
                }
            } catch {
                Write-DaemonLog "WARNING: Update-GeckoProfiles error in $($_.FullName): $_"
            }
        }
    }
}

function Apply-BrowserAutoConfig($app) {
    if ($null -eq $app -or [int]$app.port -le 0) { return }
    $isFullVpn = [bool]$script:state.full_vpn
    $spec = Resolve-BrowserSpec ([string]$app.exe) ""
    if ($null -eq $spec) {
        if (-not [bool]$app.builtin) {
            if ($app.mode -eq "chromium" -or (Test-IsChromiumApp ([string]$app.exe))) {
                Update-BrowserShortcuts ([string]$app.exe) ([int]$app.port) (-not $isFullVpn)
            } elseif ($app.mode -eq "proxy_env" -and [int]$app.port -gt 0 -and [int]$app.http_port -gt 0) {
                if (Test-IsJetBrainsIde ([string]$app.exe)) {
                    Update-ProxyEnvShortcuts ([string]$app.exe) 0 0 $false
                } else {
                    Update-ProxyEnvShortcuts ([string]$app.exe) ([int]$app.port) ([int]$app.http_port) $true
                }
            }
        }
        return
    }

    if ($spec.mode -eq "chromium_policy" -and -not [string]::IsNullOrWhiteSpace($spec.policy_key)) {
        try {
            if (-not (Test-Path $spec.policy_key)) {
                New-Item -Path $spec.policy_key -Force | Out-Null
            }
            $desired = Get-DesiredChromiumProxyPolicy ([int]$app.port) ([bool]$script:state.full_vpn)
            $curObj = Get-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue
            $curVal = if ($curObj) { [string]$curObj.ProxySettings } else { "" }
            if ([string]::IsNullOrEmpty($desired)) {
                if ($curVal -match '127\.0\.0\.1:108\d\d') {
                    Remove-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue
                    Write-DaemonLog "Suspended Chromium ProxySettings for $($spec.name) in Full VPN mode (allows AI Unlocker extension while Full VPN TUN routes traffic)"
                }
            } elseif ($curVal -ne $desired) {
                Set-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -Value $desired -Type String -ErrorAction Stop
                Write-DaemonLog "Set Chromium policy ProxySettings ($($spec.name) -> socks5://127.0.0.1:$($app.port))"
            }
            if ($spec.key -eq "msedge") {
                $curEdgeRtc = Get-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
                if (-not $curEdgeRtc -or [string]$curEdgeRtc.WebRtcLocalhostIpHandling -ne "disable_non_proxied_udp") {
                    Set-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -Value "disable_non_proxied_udp" -Type String -ErrorAction SilentlyContinue
                }
            } else {
                $curRtcObj = Get-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
                if (-not $curRtcObj -or [string]$curRtcObj.WebRtcIPHandling -ne "disable_non_proxied_udp") {
                    Set-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -Value "disable_non_proxied_udp" -Type String -ErrorAction SilentlyContinue
                }
            }
            $curDohObj = Get-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
            if (-not $curDohObj -or [string]$curDohObj.DnsOverHttpsMode -ne "off") {
                Set-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -Value "off" -Type String -ErrorAction SilentlyContinue
            }
        } catch {
            Write-DaemonLog "ERROR setting Chromium policy for $($spec.name): $_"
        }
    } elseif ($spec.mode -eq "gecko") {
        if ($isFullVpn) {
            Update-GeckoProfiles $spec.gecko_rel 0 $false $false
        } else {
            Update-GeckoProfiles $spec.gecko_rel ([int]$app.port) $true ($app.id -eq "zen")
        }
    } elseif ($spec.mode -eq "chromium_lnk") {
        if ($isFullVpn) {
            Update-BrowserShortcuts $spec.exe 0 $false
        } else {
            Update-BrowserShortcuts $spec.exe ([int]$app.port) $true
        }
    }
}

function Remove-BrowserAutoConfig($app) {
    if ($null -eq $app) { return }
    $spec = Resolve-BrowserSpec ([string]$app.exe) ""
    if ($null -eq $spec) {
        if (-not [bool]$app.builtin) {
            if ($app.mode -eq "chromium" -or (Test-IsChromiumApp ([string]$app.exe))) {
                Update-BrowserShortcuts ([string]$app.exe) 0 $false
            } elseif ($app.mode -eq "proxy_env") {
                Update-ProxyEnvShortcuts ([string]$app.exe) 0 0 $false
            }
        }
        return
    }

    if ($spec.mode -eq "chromium_policy" -and -not [string]::IsNullOrWhiteSpace($spec.policy_key)) {
        try {
            $curObj = Get-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue
            $curRtc = Get-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
            $curEdgeRtc = Get-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
            $curDoh = Get-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
            $isOursProxy = ($curObj -and ([string]$curObj.ProxySettings -match '127\.0\.0\.1:108\d\d'))
            $isOursRtcDoh = (($curDoh -and [string]$curDoh.DnsOverHttpsMode -eq "off") -and (
                ($curRtc -and [string]$curRtc.WebRtcIPHandling -eq "disable_non_proxied_udp") -or
                ($curEdgeRtc -and [string]$curEdgeRtc.WebRtcLocalhostIpHandling -eq "disable_non_proxied_udp")
            ))
            if ($isOursProxy -or $isOursRtcDoh) {
                if ($isOursProxy) { Remove-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue }
                Remove-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
                Write-DaemonLog "Removed Chromium policy ProxySettings (+WebRTC/DoH) for $($spec.name)"
            }
        } catch {}
    } elseif ($spec.mode -eq "gecko") {
        Update-GeckoProfiles $spec.gecko_rel 0 $false $false
    } elseif ($spec.mode -eq "chromium_lnk") {
        Update-BrowserShortcuts $spec.exe 0 $false
    }
}

function Remove-AllManagedChromiumPolicies {
    foreach ($pk in $script:managedPolicyKeys) {
        try {
            $curObj = Get-ItemProperty -Path $pk -Name "ProxySettings" -ErrorAction SilentlyContinue
            $curRtc = Get-ItemProperty -Path $pk -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
            $curEdgeRtc = Get-ItemProperty -Path $pk -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
            $curDoh = Get-ItemProperty -Path $pk -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
            $isOursProxy = ($curObj -and ([string]$curObj.ProxySettings -match '127\.0\.0\.1:108\d\d'))
            $isOursRtcDoh = (($curDoh -and [string]$curDoh.DnsOverHttpsMode -eq "off") -and (
                ($curRtc -and [string]$curRtc.WebRtcIPHandling -eq "disable_non_proxied_udp") -or
                ($curEdgeRtc -and [string]$curEdgeRtc.WebRtcLocalhostIpHandling -eq "disable_non_proxied_udp")
            ))
            if ($isOursProxy -or $isOursRtcDoh) {
                if ($isOursProxy) { Remove-ItemProperty -Path $pk -Name "ProxySettings" -ErrorAction SilentlyContinue }
                Remove-ItemProperty -Path $pk -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $pk -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $pk -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
                Write-DaemonLog "Cleaned ProxySettings (+WebRTC/DoH) policy: $pk"
            }
        } catch {}
    }
}

function Remove-AllManagedWebViewProxyPolicies {
    $wvKey = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    try {
        if (-not (Test-Path -LiteralPath $wvKey)) { return }
        $curItem = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue
        if ($curItem) {
            foreach ($propName in @($curItem.GetValueNames())) {
                if ([string]::IsNullOrWhiteSpace($propName)) { continue }
                $curVal = [string]$curItem.GetValue($propName)
                if ($curVal -match '^--proxy-server=http://127\.0\.0\.1:10[89]\d\d$') {
                    Remove-ItemProperty -LiteralPath $wvKey -Name $propName -ErrorAction SilentlyContinue
                }
            }
        }
    } catch {}
}

function Suspend-AllProxyHooks {
    Remove-AllManagedChromiumPolicies
    Remove-AllManagedWebViewProxyPolicies
    Remove-SpotifyProxyPrefs
    foreach ($a in $script:state.apps) {
        $spec = Resolve-BrowserSpec ([string]$a.exe) ""
        if ($spec) {
            if ($spec.mode -eq "gecko") {
                Update-GeckoProfiles $spec.gecko_rel 0 $false $false
            } elseif ($spec.mode -eq "chromium_lnk") {
                Update-BrowserShortcuts $spec.exe 0 $false
            }
        } elseif (-not [bool]$a.builtin) {
            if ($a.mode -eq "chromium" -or (Test-IsChromiumApp ([string]$a.exe))) {
                Update-BrowserShortcuts ([string]$a.exe) 0 $false
            } elseif ($a.mode -eq "proxy_env") {
                Update-ProxyEnvShortcuts ([string]$a.exe) 0 0 $false
            }
        }
    }
}

function Apply-AllEnabledProxyHooks {
    foreach ($a in $script:state.apps) {
        if ([bool]$a.enabled) {
            Apply-BrowserAutoConfig $a
        } else {
            Remove-BrowserAutoConfig $a
        }
    }
    $spApp = Get-AppById "spotify"
    if ($null -ne $spApp -and [bool]$spApp.enabled) {
        Sync-SpotifyPrefs
    } else {
        Remove-SpotifyProxyPrefs
    }
    Sync-WebViewProxyPolicies
}

function Sync-InstalledBrowsers([switch]$ClearIgnored) {
    $changed = $false
    if ($ClearIgnored -and $script:state.ignored_exes.Count -gt 0) {
        $script:state.ignored_exes = @()
        $changed = $true
    }

    # Sync installed built-in apps (remove uninstalled ones, add newly installed ones)
    $disc = Get-AppById "discord"
    $discFlag = if ($null -ne $disc) { [bool]$disc.enabled } else { [bool]$script:state.discord_tun_enabled }
    $desiredBuiltins = @(Get-InstalledBuiltinApps $discFlag $script:state.apps)
    $oldBuiltins = @($script:state.apps | Where-Object { [bool]$_.builtin })
    $oldIds = @($oldBuiltins | ForEach-Object { [string]$_.id })
    $newIds = @($desiredBuiltins | ForEach-Object { [string]$_.id })
    if (($oldIds -join ',') -ne ($newIds -join ',')) {
        $customApps = @($script:state.apps | Where-Object { -not [bool]$_.builtin })
        $script:state.apps = @($desiredBuiltins) + @($customApps)
        $changed = $true
        Write-DaemonLog "Synced installed built-in apps: [$($oldIds -join ',')] -> [$($newIds -join ',')]"
    }

    # Upgrade existing apps if they match a known browser spec, legacy app-<ts> browser ID, Chromium layout, or empty preset domains
    foreach ($a in $script:state.apps) {
        $sp = Resolve-BrowserSpec ([string]$a.exe) ""
        if ($sp) {
            if ($a.mode -ne $sp.mode) {
                $a.mode = $sp.mode
                $changed = $true
            }
            if (([string]$a.id) -match '^app-\d+$') {
                $safeMigrKey = ($sp.key -replace '[^a-z0-9_-]', '')
                if (-not [string]::IsNullOrWhiteSpace($safeMigrKey)) {
                    $canonId = "browser-" + $safeMigrKey
                    if ($null -eq (Get-AppById $canonId)) {
                        $oldBrowserId = [string]$a.id
                        $a.id = $canonId
                        $changed = $true
                        Write-DaemonLog "Migrated legacy browser entry id=$oldBrowserId -> $canonId ('$($a.name)')"
                    }
                }
            }
        } elseif (-not [bool]$a.builtin -and $a.mode -eq "proxy_env" -and (Test-IsChromiumApp ([string]$a.exe))) {
            $a.mode = "chromium"
            $changed = $true
        }
        if (-not $sp -and -not [bool]$a.builtin -and [string]::IsNullOrWhiteSpace([string]$a.domains)) {
            $pr = Resolve-CustomAppPreset ([string]$a.exe)
            if ($pr -and -not [string]::IsNullOrWhiteSpace([string]$pr.domains)) {
                $a.domains = [string]$pr.domains
                $changed = $true
                Write-DaemonLog "Backfilled preset domains for custom app '$($a.name)'"
            }
        }
    }

    $discovered = Discover-InstalledBrowsers
    foreach ($spec in $discovered) {
        $normExe = $spec.exe.ToLowerInvariant()
        if (-not $ClearIgnored) {
            $isIgnoredBrowser = $false
            foreach ($ixRaw in @($script:state.ignored_exes)) {
                $ixLow = ([string]$ixRaw).Trim().ToLowerInvariant()
                if ($ixLow -eq $normExe) { $isIgnoredBrowser = $true; break }
                $ixSp = Resolve-BrowserSpec $ixLow ""
                if ($ixSp -and $ixSp.key -eq $spec.key) { $isIgnoredBrowser = $true; break }
            }
            if ($isIgnoredBrowser) { continue }
        }

        $exists = $false
        foreach ($a in $script:state.apps) {
            $aLow = ([string]$a.exe).Trim().ToLowerInvariant()
            $aSpec = Resolve-BrowserSpec ([string]$a.exe) ""
            if ($aLow -eq $normExe -or ($aSpec -and $aSpec.key -eq $spec.key)) {
                $exists = $true
                break
            }
        }
        if ($exists) { continue }

        $used10808 = $false
        foreach ($exA in $script:state.apps) { if ([int]$exA.port -eq 10808) { $used10808 = $true } }
        if ($spec.key -eq "zen" -and -not $used10808) {
            $port = 10808
            $httpPort = 10809
        } else {
            $port = Allocate-CustomPort
            if ($port -le 0) {
                Write-DaemonLog "WARNING: Port pool exhausted while syncing browser '$($spec.name)'; skipping."
                continue
            }
            $httpPort = $port + 100
        }
        $safeKey = ($spec.key -replace '[^a-z0-9_-]', '')
        if ([string]::IsNullOrWhiteSpace($safeKey)) { $safeKey = "custom" }
        $newId = "browser-" + $safeKey
        if ($null -ne (Get-AppById $newId)) {
            $newId = "browser-" + $safeKey + "-" + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        }

        $newApp = [ordered]@{
            id          = $newId
            name        = $spec.name
            exe         = $spec.exe
            mode        = $spec.mode
            port        = $port
            http_port   = $httpPort
            enabled     = $true
            builtin     = $false
            domains     = ""
            extra_cidrs = ""
        }
        $script:state.apps = @($script:state.apps) + @($newApp)
        $changed = $true
        Write-DaemonLog "Auto-discovered browser: id=$newId name='$($spec.name)' exe='$($spec.exe)' mode=$($spec.mode) port=$port"
    }

    if ($changed) {
        Save-State
    }

    Sync-AppProxyShieldPorts
    Apply-AllEnabledProxyHooks

    return $changed
}

function Sync-AppProxyShieldPorts {
    $seen = @{}
    $listenList = New-Object System.Collections.Generic.List[int]
    $backendList = New-Object System.Collections.Generic.List[int]
    $socksList = New-Object System.Collections.Generic.List[bool]
    $strictList = New-Object System.Collections.Generic.List[bool]

    $seen[10808] = $true
    $listenList.Add(10808)
    $backendList.Add(20808)
    $socksList.Add($true)
    $strictList.Add($false)

    $seen[10812] = $true
    $listenList.Add(10812)
    $backendList.Add(20812)
    $socksList.Add($true)
    $strictList.Add($true)

    foreach ($a in $script:state.apps) {
        $p = [int]$a.port
        if ($p -gt 0 -and (-not $seen.ContainsKey($p))) {
            $seen[$p] = $true
            $listenList.Add($p)
            $backendList.Add($p + 10000)
            $socksList.Add($true)
            $strictList.Add($false)
        }
        $hp = [int]$a.http_port
        if ($hp -gt 0 -and (-not $seen.ContainsKey($hp))) {
            $seen[$hp] = $true
            $listenList.Add($hp)
            $backendList.Add($hp + 10000)
            $socksList.Add($false)
            $strictList.Add($false)
        }
    }

    try {
        $prevCount = [UnityMeshAppProxyShield]::ListeningPortCount
        $newCount = [UnityMeshAppProxyShield]::SyncPorts($listenList.ToArray(), $backendList.ToArray(), $socksList.ToArray(), $strictList.ToArray())
        if ($newCount -ne $prevCount) {
            Write-DaemonLog "Synced AppProxyShield ports ($newCount listening: $($listenList.ToArray() -join ','))"
        }
    } catch {
        Write-DaemonLog "WARNING: Sync-AppProxyShieldPorts failed: $_"
    }
}

function Sync-WebViewProxyPolicies {
    $wvKey = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    $wvMap = @{}
    $tgApp = Get-AppById "telegram"
    if ($null -ne $tgApp -and [bool]$tgApp.enabled) {
        $wvMap["Telegram.exe"]   = "--proxy-server=http://127.0.0.1:10816"
        $wvMap["AyuGram.exe"]    = "--proxy-server=http://127.0.0.1:10816"
        $wvMap["Kotatogram.exe"] = "--proxy-server=http://127.0.0.1:10816"
    }
    $serApp = Get-AppById "serein"
    if ($null -ne $serApp -and [bool]$serApp.enabled) {
        $wvMap["serein.exe"] = "--proxy-server=http://127.0.0.1:10818"
    }
    foreach ($a in $script:state.apps) {
        if (-not [bool]$a.builtin -and [bool]$a.enabled -and [int]$a.http_port -gt 0) {
            $leaf = [System.IO.Path]::GetFileName([string]$a.exe)
            if (-not [string]::IsNullOrWhiteSpace($leaf) -and (($a.mode -in @("proxy_env", "chromium", "serein_tun")) -or ($leaf -match '(?i)serein'))) {
                $wvMap[$leaf] = "--proxy-server=http://127.0.0.1:" + ([int]$a.http_port)
            }
        }
    }
    try {
        if (-not (Test-Path -LiteralPath $wvKey)) {
            if ($wvMap.Count -eq 0) { return }
            New-Item -Path $wvKey -Force | Out-Null
        }
        $updated = $false
        $curItem = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue
        if ($curItem) {
            foreach ($propName in @($curItem.GetValueNames())) {
                if ([string]::IsNullOrWhiteSpace($propName)) { continue }
                $curVal = [string]$curItem.GetValue($propName)
                if ($curVal -match '^--proxy-server=http://127\.0\.0\.1:10[89]\d\d$' -and (-not $wvMap.ContainsKey($propName))) {
                    Remove-ItemProperty -LiteralPath $wvKey -Name $propName -ErrorAction SilentlyContinue
                    $updated = $true
                }
            }
        }
        foreach ($exeName in $wvMap.Keys) {
            $argVal = $wvMap[$exeName]
            $curObj = Get-ItemProperty -LiteralPath $wvKey -Name $exeName -ErrorAction SilentlyContinue
            $curVal = if ($curObj) { [string]$curObj.$exeName } else { "" }
            if ($curVal -ne $argVal) {
                Set-ItemProperty -LiteralPath $wvKey -Name $exeName -Value $argVal -Type String -Force
                $updated = $true
            }
        }
        if ($updated) {
            Write-DaemonLog "Synced Edge WebView2 proxy policies ($($wvMap.Count) managed app(s))"
        }
    } catch {
        Write-DaemonLog "WARNING: Failed syncing Edge WebView2 proxy policies: $_"
    }
}

function Sync-TelegramWebViewPolicy {
    Sync-WebViewProxyPolicies
}

function Parse-CleanDomains([string]$rawDomains) {
    $res = @()
    if ([string]::IsNullOrWhiteSpace($rawDomains)) { return $res }
    $tokens = $rawDomains -split '[,\s;]+'
    foreach ($t in $tokens) {
        $d = $t.Trim().ToLowerInvariant()
        $d = $d -replace '^https?://', ''
        $d = $d -replace '/.*$', ''
        $d = $d -replace ':\d+$', ''
        $d = $d.TrimStart('.').Trim()
        if ($d -match '^[a-z0-9-]+(\.[a-z0-9-]+)+$') {
            if ($res -notcontains $d) { $res += $d }
        }
    }
    return $res
}

function Parse-DomainInput($val) {
    if ($null -eq $val) { return @() }
    if ($val -is [string]) {
        return @(Parse-CleanDomains $val)
    }
    $joined = (@($val) | ForEach-Object { [string]$_ }) -join ","
    return @(Parse-CleanDomains $joined)
}

function Get-AntigravityMcpDomains {
    $res = @()
    $blocked = @{
        "localhost"                        = $true
        "cloudcode-pa.googleapis.com"      = $true
        "daily-cloudcode-pa.googleapis.com"= $true
        "aicode.googleapis.com"            = $true
        "googleapis.com"                   = $true
        "google.com"                       = $true
    }
    try {
        Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            $mcpPath = Join-Path $_.FullName ".gemini\config\mcp_config.json"
            if (-not (Test-Path -LiteralPath $mcpPath -PathType Leaf)) { return }
            $raw = [System.IO.File]::ReadAllText($mcpPath, [System.Text.Encoding]::UTF8)
            if ([string]::IsNullOrWhiteSpace($raw)) { return }
            $urlMatches = [regex]::Matches($raw, 'https?://([a-zA-Z0-9.-]+)')
            foreach ($m in $urlMatches) {
                $cand = $m.Groups[1].Value
                foreach ($d in @(Parse-CleanDomains $cand)) {
                    if ($blocked.ContainsKey($d)) { continue }
                    if ($d -match '^(127\.|10\.|192\.168\.|\d+\.\d+\.\d+\.\d+$)') { continue }
                    if ($d -match '^172\.(1[6-9]|2\d|3[01])\.') { continue }
                    if ($res -notcontains $d) { $res += $d }
                }
            }
        }
    } catch {}
    return @($res)
}

$script:cachedExternalNrptSet = @{}
$script:lastExternalNrptMono = -10000.0

function Get-ExternalNrptNamespaces([switch]$Force) {
    $nowMono = Get-MonoSec
    if ((-not $Force) -and ($null -ne $script:cachedExternalNrptSet) -and (($nowMono - $script:lastExternalNrptMono) -lt 30.0)) {
        return $script:cachedExternalNrptSet
    }
    $set = @{}
    try {
        $rules = @(Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { [string]$_.Comment -ne "UnityMeshDiscord" })
        foreach ($r in $rules) {
            foreach ($nsRaw in @($r.Namespace)) {
                $nsClean = ([string]$nsRaw).Trim().TrimStart('.').ToLowerInvariant()
                if (-not [string]::IsNullOrWhiteSpace($nsClean)) {
                    $set[$nsClean] = $true
                }
            }
        }
    } catch {}
    $script:cachedExternalNrptSet = $set
    $script:lastExternalNrptMono = $nowMono
    return $script:cachedExternalNrptSet
}

function Get-ActiveTunPlan {
    $disc = Get-AppById "discord"
    $ser  = Get-AppById "serein"
    $spot = Get-AppById "spotify"
    $tg   = Get-AppById "telegram"
    $discordOn  = ($null -ne $disc -and [bool]$disc.enabled)
    $sereinOn   = ($null -ne $ser -and [bool]$ser.enabled)
    $spotifyOn  = ($null -ne $spot -and [bool]$spot.enabled)
    $telegramOn = ($null -ne $tg -and [bool]$tg.enabled)
    $discordSuiteOn = ($discordOn -or $sereinOn)

    $directSet = @{}
    foreach ($dd in @(Parse-DomainInput $script:state.custom_direct_domains)) {
        $directSet[$dd.ToLowerInvariant()] = $true
    }
    $extNrptSet = Get-ExternalNrptNamespaces

    $domains = @()
    $tunProcs = @()
    if ($discordSuiteOn) {
        foreach ($d in $script:discordDomains) {
            if ($domains -notcontains $d) { $domains += $d }
        }
        if ($discordOn) {
            foreach ($pName in @("Discord.exe", "discord.exe", "DiscordSystemHelper.exe", "DiscordPTB.exe", "DiscordCanary.exe")) {
                if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
            }
        }
        if ($sereinOn) {
            foreach ($pName in @("serein.exe", "Serein.exe")) {
                if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
            }
        }
    }
    if ($spotifyOn) {
        foreach ($d in $script:spotifyDomains) {
            if ($domains -notcontains $d) { $domains += $d }
        }
        foreach ($pName in @("Spotify.exe", "spotify.exe")) {
            if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
        }
    }
    if ($telegramOn) {
        foreach ($d in $script:telegramDomains) {
            if ($domains -notcontains $d) { $domains += $d }
        }
        foreach ($pName in @("Telegram.exe", "telegram.exe", "AyuGram.exe", "ayugram.exe", "Kotatogram.exe", "Unigram.exe")) {
            if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
        }
    }
    $customDomains = @()
    $extraCidrs = @()
    $anyDiscordVoice = $false
    $anyTelegramCidrs = $false
    foreach ($a in $script:state.apps) {
        if (-not $a.builtin -and [bool]$a.enabled) {
            $appDiscordVoice = $false
            $appTelegramCidrs = $false
            $preset = Resolve-CustomAppPreset ([string]$a.exe)
            if ($preset) {
                if ($preset.is_discord_fork) { $appDiscordVoice = $true; $anyDiscordVoice = $true }
                if ($preset.is_telegram_fork) { $appTelegramCidrs = $true; $anyTelegramCidrs = $true }
            }
            if ($a.mode -in @("discord_tun", "serein_tun")) {
                $appDiscordVoice = $true
                $anyDiscordVoice = $true
            }
            $appDoms = @(Parse-CleanDomains ([string]$a.domains))
            if (($appDoms.Count -eq 0) -and $appDiscordVoice) {
                $appDoms = @($script:discordDomains)
            } elseif ($appDoms.Count -eq 0 -and $preset -and $preset.domains) {
                $appDoms = @(Parse-CleanDomains ([string]$preset.domains))
            }
            $exeLeafLower = if (-not [string]::IsNullOrWhiteSpace([string]$a.exe)) { [System.IO.Path]::GetFileName(([string]$a.exe).Trim().Trim('"')).ToLowerInvariant() } else { "" }
            if ($exeLeafLower -eq "antigravity.exe") {
                foreach ($agProc in @("language_server.exe", "language_server_windows_x64.exe", "antigravity-tools.exe")) {
                    if ($tunProcs -notcontains $agProc) { $tunProcs += $agProc }
                }
                foreach ($agDom in @($script:antigravityCoreDomains)) {
                    $agLow = $agDom.ToLowerInvariant()
                    if (-not $directSet.ContainsKey($agLow) -and (-not $extNrptSet.ContainsKey($agLow)) -and (-not (Test-IsAiBypassDomain $agLow))) {
                        if ($customDomains -notcontains $agDom) { $customDomains += $agDom }
                        if ($domains -notcontains $agDom) { $domains += $agDom }
                    }
                }
                foreach ($mcpDom in @(Get-AntigravityMcpDomains)) {
                    $mcpLow = $mcpDom.ToLowerInvariant()
                    if (-not $directSet.ContainsKey($mcpLow) -and (-not $extNrptSet.ContainsKey($mcpLow)) -and (-not (Test-IsAiBypassDomain $mcpLow))) {
                        if ($customDomains -notcontains $mcpDom) { $customDomains += $mcpDom }
                        if ($domains -notcontains $mcpDom) { $domains += $mcpDom }
                    }
                }
            }
            if ($appDoms.Count -gt 0) {
                foreach ($d in $appDoms) {
                    $dLow = $d.ToLowerInvariant()
                    if ($directSet.ContainsKey($dLow) -or $extNrptSet.ContainsKey($dLow) -or (Test-IsAiBypassDomain $dLow)) { continue }
                    if ($customDomains -notcontains $d) { $customDomains += $d }
                    if ($domains -notcontains $d) { $domains += $d }
                    if ($d -eq "discord.com") { $appDiscordVoice = $true; $anyDiscordVoice = $true }
                    if ($d -eq "telegram.org") { $appTelegramCidrs = $true; $anyTelegramCidrs = $true }
                }
            }
            $appHasExtraCidrs = $false
            if (-not [string]::IsNullOrWhiteSpace([string]$a.extra_cidrs)) {
                foreach ($tok in ([string]$a.extra_cidrs -split '[,;\s]+')) {
                    $c = $tok.Trim()
                    if ((Test-SafeExtraCidr $c)) {
                        $appHasExtraCidrs = $true
                        if ($extraCidrs -notcontains $c) { $extraCidrs += $c }
                    }
                }
            }
            if ($appDoms.Count -gt 0 -or $appHasExtraCidrs -or $appDiscordVoice -or $appTelegramCidrs -or ($a.mode -in @("proxy_env", "chromium", "discord_tun", "serein_tun"))) {
                $leaf = [System.IO.Path]::GetFileName([string]$a.exe)
                if (-not [string]::IsNullOrWhiteSpace($leaf)) {
                    if ($tunProcs -notcontains $leaf) { $tunProcs += $leaf }
                    $lowLeaf = $leaf.ToLowerInvariant()
                    if ($tunProcs -notcontains $lowLeaf) { $tunProcs += $lowLeaf }
                    if ($appDiscordVoice -and $lowLeaf.Contains("discord")) {
                        if ($tunProcs -notcontains "DiscordSystemHelper.exe") { $tunProcs += "DiscordSystemHelper.exe" }
                    }
                }
            }
        }
    }
    foreach ($cpd in @(Parse-DomainInput $script:state.custom_proxy_domains)) {
        $cpdLow = $cpd.ToLowerInvariant()
        if (-not $directSet.ContainsKey($cpdLow) -and (-not $extNrptSet.ContainsKey($cpdLow)) -and (-not (Test-IsAiBypassDomain $cpdLow))) {
            if ($customDomains -notcontains $cpd) { $customDomains += $cpd }
            if ($domains -notcontains $cpd) { $domains += $cpd }
        }
    }
    foreach ($cdnDom in $script:robloxCdnDomains) {
        if ($domains -notcontains $cdnDom) { $domains += $cdnDom }
    }
    $fullVpnOn = [bool]$script:state.full_vpn
    return [ordered]@{
        discord_on            = $discordOn
        serein_on             = $sereinOn
        spotify_on            = $spotifyOn
        telegram_on           = $telegramOn
        full_vpn              = $fullVpnOn
        custom_discord_voice  = $anyDiscordVoice
        custom_telegram_cidrs = $anyTelegramCidrs
        custom_domains        = $customDomains
        cdn_proxy_domains     = @($script:robloxCdnDomains)
        extra_cidrs           = $extraCidrs
        domains               = $domains
        procs                 = $tunProcs
        need_singbox          = ($fullVpnOn -or $discordOn -or $sereinOn -or $telegramOn -or $anyDiscordVoice -or $anyTelegramCidrs -or ($customDomains.Count -gt 0) -or ($extraCidrs.Count -gt 0) -or ($script:robloxCdnDomains.Count -gt 0))
    }
}



function Add-DiscordNrpt([string[]]$domains, [switch]$GlobalRoot) {
    try {
        $existing = Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" }
        if ($existing) {
            $existing | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue
        }
        if ($GlobalRoot) {
            Add-DnsClientNrptRule -Namespace @(".") -NameServers "172.20.0.2" -Comment "UnityMeshDiscord" -DisplayName "UnityMeshFullVpn" -ErrorAction Stop | Out-Null
            $script:cachedNrpt = $true
            Write-DaemonLog "NRPT root rule enabled ('.' -> 172.20.0.2)"
            return
        }
        if (-not $domains -or $domains.Count -eq 0) {
            $script:cachedNrpt = $false
            return
        }
        $namespaces = @()
        foreach ($d in $domains) {
            $clean = $d.Trim().TrimStart('.')
            if (-not [string]::IsNullOrWhiteSpace($clean)) {
                $namespaces += $clean
                $namespaces += ".$clean"
            }
        }
        Add-DnsClientNrptRule -Namespace $namespaces -NameServers "172.20.0.2" -Comment "UnityMeshDiscord" -DisplayName "UnityMeshDiscord" -ErrorAction Stop | Out-Null
        $script:cachedNrpt = $true
        Write-DaemonLog "NRPT rules enabled ($($namespaces.Count) namespaces -> 172.20.0.2)"
    } catch {
        Write-DaemonLog "ERROR adding NRPT rules: $_"
    }
}

function Remove-DiscordNrpt {
    try {
        $existing = Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" }
        if ($existing) {
            $existing | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue
            Write-DaemonLog "NRPT rules removed."
        }
        $script:cachedNrpt = $false
    } catch {
        Write-DaemonLog "ERROR removing NRPT rules: $_"
    }
}



function Diagnose-AppTraffic($app) {
    $appName = [string]$app.name
    $mode = [string]$app.mode
    $appPort = [int]$app.port
    $appHttpPort = [int]$app.http_port
    $exePath = [string]$app.exe
    $exeLeaf = if ([string]::IsNullOrWhiteSpace($exePath)) { "" } else { [System.IO.Path]::GetFileName($exePath).ToLowerInvariant() }

    $pids = @()
    if (-not [string]::IsNullOrWhiteSpace($exeLeaf)) {
        try {
            $procs = @(Get-CimInstance Win32_Process -Filter ("Name='" + $exeLeaf.Replace("'", "''") + "'") -ErrorAction SilentlyContinue)
            if (-not [string]::IsNullOrWhiteSpace($exePath) -and $procs.Count -gt 1) {
                $exact = @($procs | Where-Object { $_.ExecutablePath -and ($_.ExecutablePath.ToLowerInvariant() -eq $exePath.ToLowerInvariant()) })
                if ($exact.Count -gt 0) { $procs = $exact }
            }
            $pids = @($procs | ForEach-Object { [int]$_.ProcessId } | Where-Object { $_ -gt 0 })
        } catch {}
    }

    if (-not $script:vpnEnabled) {
        return ('{{"ok":true,"status":"off","app_name":"{0}","mode":"{1}","port":{2},"pids":{3},"via_proxy":0,"via_tun":0,"direct":0,"udp":0,"summary":"{4}","hint":"{5}","sample_direct":[]}}' -f `
            (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort, $pids.Count,
            (Escape-JsonAscii "VPN сейчас выключен — весь трафик идёт напрямую."),
            (Escape-JsonAscii "Включите главный тумблер VPN на вкладке «Главная» и повторите проверку."))
    }

    if (-not [bool]$app.enabled) {
        return ('{{"ok":true,"status":"off","app_name":"{0}","mode":"{1}","port":{2},"pids":{3},"via_proxy":0,"via_tun":0,"direct":0,"udp":0,"summary":"{4}","hint":"{5}","sample_direct":[]}}' -f `
            (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort, $pids.Count,
            (Escape-JsonAscii "Для этой программы VPN отключён в списке."),
            (Escape-JsonAscii "Включите переключатель рядом с программой и перезапустите её."))
    }

    if ($pids.Count -eq 0) {
        return ('{{"ok":true,"status":"idle","app_name":"{0}","mode":"{1}","port":{2},"pids":0,"via_proxy":0,"via_tun":0,"direct":0,"udp":0,"summary":"{3}","hint":"{4}","sample_direct":[]}}' -f `
            (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort,
            (Escape-JsonAscii "Процесс не запущен."),
            (Escape-JsonAscii "Откройте программу (или нажмите ▶ рядом с ней) и нажмите «Повторить»."))
    }

    $viaProxy = 0
    $viaTun = 0
    $direct = 0
    $udpCount = 0
    $directSamples = New-Object System.Collections.Generic.List[string]

    try {
        $conns = @(Get-NetTCPConnection -OwningProcess $pids -ErrorAction SilentlyContinue)
        foreach ($c in $conns) {
            $stStr = [string]$c.State
            if ($stStr -ne "Established" -and $stStr -ne "SynSent") { continue }
            $remIp = [string]$c.RemoteAddress
            $remPort = [int]$c.RemotePort
            $locIp = [string]$c.LocalAddress

            $isLoop = ($remIp -like "127.*" -or $remIp -eq "::1" -or $remIp -eq "0.0.0.0" -or $remIp -eq "::")
            $isLan = ($remIp -like "192.168.*" -or $remIp -like "10.*" -or $remIp -like "fe80:*" -or $remIp -like "169.254.*")
            if (-not $isLan -and $remIp -match '^172\.(1[6-9]|2[0-9]|3[0-1])\.') { $isLan = $true }

            if (($remIp -eq "127.0.0.1" -or $remIp -eq "::1") -and (($remPort -ge 10808 -and $remPort -le 10899) -or ($appPort -gt 0 -and $remPort -eq $appPort) -or ($appHttpPort -gt 0 -and $remPort -eq $appHttpPort))) {
                $viaProxy++
            } elseif ($locIp -eq "172.20.0.1" -or $locIp -eq "fdfe:dcba:9876::1" -or $remIp -like "198.18.*" -or $remIp -like "198.19.*") {
                $viaTun++
            } elseif ($isLoop -or $isLan) {
                continue
            } else {
                $direct++
                $ep = "${remIp}:${remPort}"
                if ($directSamples.Count -lt 5 -and ($directSamples -notcontains $ep)) {
                    $directSamples.Add($ep)
                }
            }
        }
        $udps = @(Get-NetUDPEndpoint -OwningProcess $pids -ErrorAction SilentlyContinue)
        $udpCount = $udps.Count
    } catch {}

    $status = "idle"
    $summary = ""
    $hint = ""
    $isTunApp = ($mode -in @("discord_tun", "serein_tun", "telegram_tun"))

    if ($viaProxy -gt 0 -or $viaTun -gt 0) {
        if ($direct -gt 0 -and -not $isTunApp) {
            $status = "warn"
            $summary = "Часть идёт через VPN (прокси: $viaProxy, Mini-TUN: $viaTun), но ещё $direct напрямую."
            if ($mode -in @("chromium_policy", "gecko", "chromium_lnk")) {
                $hint = "Прямые соединения могут относиться к обходу AI-сервисов/LAN или к старым вкладкам. Если сайты идут мимо VPN — нажмите «Починить»."
            } else {
                $hint = "Старые сокеты остались в обход VPN до обновления маршрутов. Нажмите «Починить» ниже."
            }
        } else {
            $status = "ok"
            $summary = "Трафик программы идёт через VPN (прокси: $viaProxy, Mini-TUN: $viaTun)."
            $hint = "Соединения маршрутизируются корректно."
        }
    } elseif ($direct -gt 0) {
        $status = "warn"
        $summary = "Все $direct активных соединений идут НАПРЯМУЮ в обход VPN!"
        if ($mode -in @("chromium_policy", "gecko")) {
            $hint = "Нажмите «Починить» — мы закроем фоновые процессы браузера, обновим политики/DNS и перезапустим его."
        } elseif ($mode -in @("chromium", "chromium_lnk")) {
            $hint = "Нажмите «Починить» — мы перезапустим программу с прокси-флагами --proxy-server и очистим DNS."
        } elseif ($isTunApp) {
            $hint = "Проверьте Mini-TUN и NRPT или нажмите «Починить» для перезапуска клиента через туннель."
        } else {
            $hint = "Нажмите «Починить» — мы добавим маршруты для прямых IP в Mini-TUN и перезапустим программу с прокси."
        }
    } else {
        $status = "idle"
        $summary = "Активных внешних TCP-соединений сейчас нет (процессов: $($pids.Count))."
        $hint = "Откройте страницу или запустите загрузку внутри программы и нажмите «Повторить»."
    }

    return ('{{"ok":true,"status":"{0}","app_name":"{1}","mode":"{2}","port":{3},"pids":{4},"via_proxy":{5},"via_tun":{6},"direct":{7},"udp":{8},"summary":"{9}","hint":"{10}","sample_direct":{11}}}' -f `
        (Escape-JsonAscii $status), (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort, $pids.Count,
        $viaProxy, $viaTun, $direct, $udpCount, (Escape-JsonAscii $summary), (Escape-JsonAscii $hint),
        (Format-JsonStringArray $directSamples.ToArray()))
}

function Test-Ipv4InCidr([string]$ipStr, [string]$cidr) {
    try {
        $parts = $cidr.Split('/')
        if ($parts.Length -ne 2) { return $false }
        $prefix = [int]$parts[1]
        if ($prefix -lt 0 -or $prefix -gt 32) { return $false }
        [System.Net.IPAddress]$ipObj = $null
        [System.Net.IPAddress]$netObj = $null
        if (-not [System.Net.IPAddress]::TryParse($ipStr, [ref]$ipObj)) { return $false }
        if (-not [System.Net.IPAddress]::TryParse($parts[0], [ref]$netObj)) { return $false }
        $ib = $ipObj.GetAddressBytes()
        $nb = $netObj.GetAddressBytes()
        if ($ib.Length -ne 4 -or $nb.Length -ne 4) { return $false }
        [int64]$ipU = ([int64]$ib[0] -shl 24) -bor ([int64]$ib[1] -shl 16) -bor ([int64]$ib[2] -shl 8) -bor [int64]$ib[3]
        [int64]$netU = ([int64]$nb[0] -shl 24) -bor ([int64]$nb[1] -shl 16) -bor ([int64]$nb[2] -shl 8) -bor [int64]$nb[3]
        [int64]$mask = if ($prefix -eq 0) { [int64]0 } else { (([int64]0xFFFFFFFFL) -shl (32 - $prefix)) -band [int64]0xFFFFFFFFL }
        return (($ipU -band $mask) -eq ($netU -band $mask))
    } catch {
        return $false
    }
}

function Test-SafeExtraCidr([string]$cidr) {
    try {
        if ([string]::IsNullOrWhiteSpace($cidr)) { return $false }
        $parts = $cidr.Trim().Split('/')
        if ($parts.Length -ne 2) { return $false }
        [int]$prefix = 0
        if (-not [int]::TryParse($parts[1], [ref]$prefix)) { return $false }
        if ($prefix -lt 20 -or $prefix -gt 32) { return $false }

        [System.Net.IPAddress]$ipObj = $null
        if (-not [System.Net.IPAddress]::TryParse($parts[0], [ref]$ipObj)) { return $false }
        $b = $ipObj.GetAddressBytes()
        if ($b.Length -ne 4) { return $false }
        $ipOnly = $ipObj.ToString()

        if ($ipOnly -match '^(127\.|10\.|192\.168\.|169\.254\.|0\.|198\.1[89]\.)') { return $false }
        if ($ipOnly -match '^172\.(1[6-9]|2\d|3[01])\.') { return $false }
        if ($b[0] -eq 100 -and $b[1] -ge 64 -and $b[1] -le 127) { return $false }
        if ($b[0] -ge 224) { return $false }
        if (Test-Ipv4InCidr $ipOnly "128.116.0.0/17") { return $false }

        foreach ($dnsResCidr in @(
            "1.1.1.0/24", "1.0.0.0/24", "8.8.8.0/24", "8.8.4.0/24",
            "9.9.9.0/24", "149.112.112.0/24", "77.88.8.0/24",
            "208.67.222.0/24", "208.67.220.0/24"
        )) {
            if (Test-Ipv4InCidr $ipOnly $dnsResCidr) { return $false }
        }
        if ($script:vpnServerHost -and ($script:vpnServerHost -match '^\d{1,3}(\.\d{1,3}){3}$')) {
            if (Test-Ipv4InCidr $script:vpnServerHost $cidr) { return $false }
            $vo = $script:vpnServerHost.Split('.')
            if (Test-Ipv4InCidr $ipOnly "$($vo[0]).$($vo[1]).$($vo[2]).0/24") { return $false }
        }
        if ($script:cachedLocalDns -and ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$')) {
            if (Test-Ipv4InCidr $script:cachedLocalDns $cidr) { return $false }
        }
        return $true
    } catch {
        return $false
    }
}

function Invoke-AppAutoFix($app) {
    $appName = [string]$app.name
    $mode = [string]$app.mode
    $appPort = [int]$app.port
    $appHttpPort = [int]$app.http_port
    $exePath = [string]$app.exe
    $exeLeaf = if ([string]::IsNullOrWhiteSpace($exePath)) { "" } else { [System.IO.Path]::GetFileName($exePath).ToLowerInvariant() }

    $didEnableVpn = $false
    $stateDirty = $false
    if (-not $script:vpnEnabled) {
        Enable-Vpn
        $didEnableVpn = $true
    }
    if (-not [bool]$app.enabled) {
        $app.enabled = $true
        if ($app.id -eq "discord") { $script:state.discord_tun_enabled = $true }
        $stateDirty = $true
        if ([int]$app.port -gt 0) {
            if (-not (Hot-UpdateXrayRouting)) {
                Start-Xray $true | Out-Null
            }
        }
    }

    $procs = @()
    $resolvedExe = ""
    if (-not [string]::IsNullOrWhiteSpace($exeLeaf)) {
        try {
            $rawProcs = @(Get-CimInstance Win32_Process -Filter ("Name='" + $exeLeaf.Replace("'", "''") + "'") -ErrorAction SilentlyContinue)
            $safeProcs = New-Object System.Collections.Generic.List[object]
            foreach ($pr in $rawProcs) {
                $prId = [int]$pr.ProcessId
                if ($prId -le 4 -or $prId -eq $PID) { continue }
                $prExe = [string]$pr.ExecutablePath
                if (-not [string]::IsNullOrWhiteSpace($prExe)) {
                    if (-not (Test-SafeLocalAppExe $prExe)) { continue }
                    if (-not [bool]$app.builtin -and -not [string]::IsNullOrWhiteSpace($exePath)) {
                        if ($prExe.ToLowerInvariant() -ne $exePath.Trim().Trim('"').ToLowerInvariant()) { continue }
                    }
                } elseif (-not [bool]$app.builtin) {
                    continue
                }
                try {
                    $gp = Get-Process -Id $prId -ErrorAction SilentlyContinue
                    if ($null -eq $gp -or $gp.SessionId -eq 0) { continue }
                } catch { continue }

                $safeProcs.Add($pr)
                if ([string]::IsNullOrWhiteSpace($resolvedExe) -and $prExe -and (Test-Path -LiteralPath $prExe -PathType Leaf)) {
                    $resolvedExe = $prExe
                }
            }
            $procs = $safeProcs.ToArray()
        } catch {}
    }
    $pids = @($procs | ForEach-Object { [int]$_.ProcessId } | Where-Object { $_ -gt 0 })

    $addedCidrs = New-Object System.Collections.Generic.List[string]
    if (-not [bool]$app.builtin -and ($mode -in @("proxy_env", "chromium")) -and $pids.Count -gt 0) {
        $existingRoutes = @()
        try {
            $existingRoutes = @(Get-NetRoute -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object { [string]$_.DestinationPrefix })
        } catch {}
        $currentExtra = New-Object System.Collections.Generic.List[string]
        if (-not [string]::IsNullOrWhiteSpace([string]$app.extra_cidrs)) {
            foreach ($tok in ([string]$app.extra_cidrs -split '[,;\s]+')) {
                $c = $tok.Trim()
                if ((Test-SafeExtraCidr $c) -and ($currentExtra -notcontains $c)) {
                    $currentExtra.Add($c)
                }
            }
        }

        try {
            $conns = @(Get-NetTCPConnection -OwningProcess $pids -ErrorAction SilentlyContinue)
            foreach ($c in $conns) {
                $stStr = [string]$c.State
                if ($stStr -ne "Established" -and $stStr -ne "SynSent") { continue }
                $remIp = [string]$c.RemoteAddress
                $locIp = [string]$c.LocalAddress
                if ($remIp -notmatch '^\d{1,3}(\.\d{1,3}){3}$') { continue }
                if ($locIp -eq "172.20.0.1") { continue }

                $octs = $remIp.Split('.')
                $subnet24 = "$($octs[0]).$($octs[1]).$($octs[2]).0/24"
                if (-not (Test-SafeExtraCidr $subnet24)) { continue }

                $covered = $false
                foreach ($er in $existingRoutes) {
                    if (Test-Ipv4InCidr $remIp $er) { $covered = $true; break }
                }
                if (-not $covered) {
                    foreach ($ce in $currentExtra) {
                        if (Test-Ipv4InCidr $remIp $ce) { $covered = $true; break }
                    }
                }
                if (-not $covered -and $currentExtra.Count -lt 16) {
                    if ($currentExtra -notcontains $subnet24) {
                        $currentExtra.Add($subnet24)
                        $addedCidrs.Add($subnet24)
                    }
                }
            }
        } catch {}

        if ($addedCidrs.Count -gt 0) {
            $app.extra_cidrs = ($currentExtra -join ", ")
            $stateDirty = $true
            Write-DaemonLog "AutoFix learned CIDRs for '$appName': $($addedCidrs -join ', ')"
        }
    }

    if ($stateDirty) {
        Save-State
    }

    Apply-BrowserAutoConfig $app
    if ($app.id -eq "spotify") { Sync-SpotifyPrefs }
    Sync-WebViewProxyPolicies
    Sync-AppProxyShieldPorts
    if ($script:vpnEnabled -and $appPort -gt 0) {
        try { [UnityMeshAppProxyShield]::ClosePortSessions($appPort) } catch {}
        if ($appHttpPort -gt 0) {
            try { [UnityMeshAppProxyShield]::ClosePortSessions($appHttpPort) } catch {}
        }
        $backendPort = $appPort + 10000
        if ((-not (Test-PortListening $backendPort)) -or (-not (Test-PortListening $appPort))) {
            Write-DaemonLog "AutoFix detected missing proxy listener for '$appName' (shield=:$appPort, backend=:$backendPort); restarting xray..."
            Start-Xray $true -ForceHy2Restart | Out-Null
            Sync-AppProxyShieldPorts
        }
    }
    $isTunModeApp = ($mode -in @("discord_tun", "serein_tun", "telegram_tun"))
    if ($addedCidrs.Count -gt 0 -or $isTunModeApp -or ($stateDirty -and (-not $didEnableVpn) -and (Test-AppNeedsTunSync $app))) {
        Sync-SingBoxAndNrpt
    }
    Flush-SystemDnsCache

    $killedCount = 0
    if ($pids.Count -gt 0) {
        $isBrowserApp = ($mode -in @("chromium_policy", "chromium_lnk", "gecko", "chromium"))
        if ($isBrowserApp) {
            $sentClose = $false
            foreach ($procId in $pids) {
                try {
                    $gpWin = Get-Process -Id $procId -ErrorAction SilentlyContinue
                    if ($null -ne $gpWin -and $gpWin.MainWindowHandle -ne [IntPtr]::Zero) {
                        if ($gpWin.CloseMainWindow()) { $sentClose = $true }
                    }
                } catch {}
            }
            if ($sentClose) {
                $graceDeadline = (Get-Date).AddMilliseconds(2500)
                while ((Get-Date) -lt $graceDeadline) {
                    $anyStill = $false
                    foreach ($procId in $pids) {
                        if (Get-Process -Id $procId -ErrorAction SilentlyContinue) {
                            $anyStill = $true
                            break
                        }
                    }
                    if (-not $anyStill) { break }
                    Start-Sleep -Milliseconds 100
                }
            }
        }

        $survivingPids = New-Object System.Collections.Generic.List[int]
        $parentPids = New-Object System.Collections.Generic.List[int]
        $childPids = New-Object System.Collections.Generic.List[int]
        $cmdByPid = @{}
        foreach ($prObj in $procs) {
            $cmdByPid[[int]$prObj.ProcessId] = [string]$prObj.CommandLine
        }
        foreach ($procId in $pids) {
            if (Get-Process -Id $procId -ErrorAction SilentlyContinue) {
                $survivingPids.Add($procId)
                $pCmd = if ($cmdByPid.ContainsKey($procId)) { [string]$cmdByPid[$procId] } else { "" }
                if ($isBrowserApp -and ($pCmd -match '(?i)(^|\s)--type=')) {
                    $childPids.Add($procId)
                } else {
                    $parentPids.Add($procId)
                }
            }
        }
        if ($survivingPids.Count -eq 0) {
            $killedCount = $pids.Count
        } else {
            # Kill root browser/app processes first so multi-process browsers do not respawn renderers mid-loop
            foreach ($procId in $parentPids) {
                try {
                    Stop-Process -Id $procId -Force -ErrorAction Stop
                    $killedCount++
                } catch {}
            }
            if ($isBrowserApp -and $parentPids.Count -gt 0 -and $childPids.Count -gt 0) {
                Start-Sleep -Milliseconds 250
            }
            foreach ($procId in $childPids) {
                if (-not (Get-Process -Id $procId -ErrorAction SilentlyContinue)) { continue }
                try {
                    Stop-Process -Id $procId -Force -ErrorAction Stop
                    $killedCount++
                } catch {}
            }
            $waitDeadline = (Get-Date).AddMilliseconds(3500)
            while ((Get-Date) -lt $waitDeadline) {
                $stillAlive = $false
                foreach ($procId in $survivingPids) {
                    if (Get-Process -Id $procId -ErrorAction SilentlyContinue) {
                        $stillAlive = $true
                        break
                    }
                }
                if (-not $stillAlive) { break }
                Start-Sleep -Milliseconds 100
            }
            # Mop up any child processes spawned while terminating and wait for full exit so profile locks release
            if ($isBrowserApp -and (-not [string]::IsNullOrWhiteSpace($exeLeaf))) {
                $stragglerKilledIds = New-Object System.Collections.Generic.List[int]
                try {
                    $stragglers = @(Get-CimInstance Win32_Process -Filter ("Name='" + $exeLeaf.Replace("'", "''") + "'") -ErrorAction SilentlyContinue)
                    foreach ($stPr in $stragglers) {
                        $stId = [int]$stPr.ProcessId
                        if ($stId -le 4 -or $stId -eq $PID) { continue }
                        $stExe = [string]$stPr.ExecutablePath
                        if (-not [bool]$app.builtin -and (-not [string]::IsNullOrWhiteSpace($exePath))) {
                            if ([string]::IsNullOrWhiteSpace($stExe) -or ($stExe.ToLowerInvariant() -ne $exePath.Trim().Trim('"').ToLowerInvariant())) { continue }
                        }
                        try {
                            $gpSt = Get-Process -Id $stId -ErrorAction SilentlyContinue
                            if ($null -eq $gpSt -or $gpSt.SessionId -eq 0) { continue }
                            Stop-Process -Id $stId -Force -ErrorAction Stop
                            $killedCount++
                            $stragglerKilledIds.Add($stId)
                        } catch {}
                    }
                } catch {}
                if ($stragglerKilledIds.Count -gt 0) {
                    $stDeadline = (Get-Date).AddMilliseconds(1500)
                    while ((Get-Date) -lt $stDeadline) {
                        $stAlive = $false
                        foreach ($stPid in $stragglerKilledIds) {
                            if (Get-Process -Id $stPid -ErrorAction SilentlyContinue) { $stAlive = $true; break }
                        }
                        if (-not $stAlive) { break }
                        Start-Sleep -Milliseconds 100
                    }
                }
            }
        }
    }

    $launchExe = ""
    if ((Test-SafeLocalAppExe $exePath) -and (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        $launchExe = $exePath
    } elseif ((Test-SafeLocalAppExe $resolvedExe)) {
        $launchExe = $resolvedExe
    }

    $relaunch = (-not [string]::IsNullOrWhiteSpace($launchExe))
    $relaunchJson = if ($relaunch) { "true" } else { "false" }
    $fullVpnJson = if ([bool]$script:state.full_vpn) { "true" } else { "false" }
    $msg = "Готово: закрыто процессов=$killedCount"
    if ($addedCidrs.Count -gt 0) { $msg += ", добавлено подсетей=$($addedCidrs.Count)" }
    if ($relaunch) { $msg += ", перезапуск..." }

    Write-DaemonLog "AutoFix app='$appName' killed=$killedCount addedCidrs=$($addedCidrs.Count) relaunch=$relaunch exe='$launchExe'"
    return ('{{"ok":true,"relaunch":{0},"full_vpn":{1},"exe":"{2}","mode":"{3}","port":{4},"http_port":{5},"killed":{6},"added_cidrs":{7},"message":"{8}"}}' -f `
        $relaunchJson,
        $fullVpnJson,
        (Escape-JsonAscii $launchExe),
        (Escape-JsonAscii $mode),
        $appPort,
        $appHttpPort,
        $killedCount,
        (Format-JsonStringArray $addedCidrs.ToArray()),
        (Escape-JsonAscii $msg))
}

function Allocate-CustomPort {
    $used = @{}
    foreach ($a in $script:state.apps) {
        if ([int]$a.port -gt 0) { $used[[int]$a.port] = $true }
    }
    for ($p = 10820; $p -le 10890; $p++) {
        if (-not $used.ContainsKey($p) -and
            (-not (Test-PortListening $p)) -and
            (-not (Test-PortListening ($p + 100))) -and
            (-not (Test-PortListening ($p + 10000))) -and
            (-not (Test-PortListening ($p + 10100)))) {
            return $p
        }
    }
    return 0
}
