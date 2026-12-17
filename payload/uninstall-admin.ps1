param(
    [switch]$PauseOnEnd
)

$ErrorActionPreference = 'Continue'
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $OutputEncoding = [System.Text.Encoding]::UTF8
} catch {}
$base = "C:\Users\Public\Documents\UnityMeshVPN"
$xrayExe = "$base\bin\xray.exe"
$sbExe   = "$base\bin\sing-box.exe"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Error "uninstall-admin.ps1 must run as Administrator."
    exit 1
}

Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue | ForEach-Object {
    Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
    Write-Output "Stopped UnityMeshVPN.exe PID=$($_.Id)"
}

$svc = Get-Service -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
if ($svc) {
    if ($svc.Status -ne 'Stopped') {
        Stop-Service -Name "UnityMeshVPN" -Force -ErrorAction SilentlyContinue
        try { $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(8)) } catch {}
    }
    & sc.exe delete UnityMeshVPN | Out-Null
    Write-Output "Removed Windows Service UnityMeshVPN."
}

$task = Get-ScheduledTask -TaskName "UnityMeshVPN" -ErrorAction SilentlyContinue
if ($task) {
    Stop-ScheduledTask -TaskName "UnityMeshVPN" -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName "UnityMeshVPN" -Confirm:$false -ErrorAction SilentlyContinue
    Write-Output "Removed Scheduled Task UnityMeshVPN."
}

Get-CimInstance Win32_Process -Filter "Name='UnityMeshService.exe' OR Name='xray.exe' OR Name='sing-box.exe' OR Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -eq "$base\UnityMeshService.exe" -or
    $_.ExecutablePath -eq $xrayExe -or
    $_.ExecutablePath -eq $sbExe -or
    ($_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\(run-vpn|logs\\geodata-worker)\.ps1'))
} | ForEach-Object {
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
    Write-Output "Stopped $($_.Name) PID=$($_.ProcessId)"
}

$stopDeadline = (Get-Date).AddSeconds(5)
while ((Get-Date) -lt $stopDeadline) {
    $guiAlive = Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
    $svcAlive = Get-Process -Name "UnityMeshService" -ErrorAction SilentlyContinue
    $coreAlive = Get-CimInstance Win32_Process -Filter "Name='xray.exe' OR Name='sing-box.exe' OR Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -eq $xrayExe -or
        $_.ExecutablePath -eq $sbExe -or
        ($_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\(run-vpn|logs\\geodata-worker)\.ps1'))
    }
    $tunAlive = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -ErrorAction SilentlyContinue
    if (-not $guiAlive -and -not $svcAlive -and -not $coreAlive -and -not $tunAlive) { break }
    Start-Sleep -Milliseconds 200
}

$rules = @(Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" })
if ($rules.Count -gt 0) {
    $rules | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue
    Write-Output "Removed $($rules.Count) UnityMeshDiscord NRPT rule(s)."
}

# Clean Chromium browser ProxySettings policies set by UnityMeshVPN (preserve unrelated policy values)
foreach ($pk in @(
    "HKLM:\SOFTWARE\Policies\Microsoft\Edge",
    "HKLM:\SOFTWARE\Policies\Google\Chrome",
    "HKLM:\SOFTWARE\Policies\BraveSoftware\Brave",
    "HKLM:\SOFTWARE\Policies\Vivaldi",
    "HKLM:\SOFTWARE\Policies\Chromium"
)) {
    $pObj = Get-ItemProperty -Path $pk -Name "ProxySettings" -ErrorAction SilentlyContinue
    $r1Obj = Get-ItemProperty -Path $pk -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
    $r2Obj = Get-ItemProperty -Path $pk -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
    $dObj = Get-ItemProperty -Path $pk -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
    $isOursP = ($pObj -and ([string]$pObj.ProxySettings -match '127\.0\.0\.1:108\d\d'))
    $isOursR = (($dObj -and [string]$dObj.DnsOverHttpsMode -eq "off") -and (
        ($r1Obj -and [string]$r1Obj.WebRtcIPHandling -eq "disable_non_proxied_udp") -or
        ($r2Obj -and [string]$r2Obj.WebRtcLocalhostIpHandling -eq "disable_non_proxied_udp")
    ))
    if ($isOursP -or $isOursR) {
        if ($isOursP) { Remove-ItemProperty -Path $pk -Name "ProxySettings" -ErrorAction SilentlyContinue }
        Remove-ItemProperty -Path $pk -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
        Remove-ItemProperty -Path $pk -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
        Remove-ItemProperty -Path $pk -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
        Write-Output "Removed UnityMeshVPN ProxySettings (+WebRTC/DoH) policy: $pk"
    }
}

$wvKey = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
if (Test-Path -LiteralPath $wvKey) {
    $wvItem = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue
    if ($wvItem) {
        foreach ($propName in @($wvItem.GetValueNames())) {
            if ([string]::IsNullOrWhiteSpace($propName)) { continue }
            $wVal = [string]$wvItem.GetValue($propName)
            if ($wVal -match '127\.0\.0\.1:10[89]\d\d') {
                Remove-ItemProperty -LiteralPath $wvKey -Name $propName -ErrorAction SilentlyContinue
                Write-Output "Removed UnityMeshVPN WebView2 policy for $propName"
            }
        }
    }
}

# Clean up Gecko user.js, Spotify prefs, browser shortcuts, and app shortcuts across user profiles so apps don't break after uninstall
$allDesktopDirs = New-Object System.Collections.Generic.List[string]
Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
    $u = $_.FullName
    foreach ($d in @("$u\Desktop", "$u\OneDrive\Desktop")) {
        if ((Test-Path -LiteralPath $d) -and (-not $allDesktopDirs.Contains($d))) { $allDesktopDirs.Add($d) }
    }
    Get-ChildItem "$u\OneDrive - *\Desktop" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        if (-not $allDesktopDirs.Contains($_.FullName)) { $allDesktopDirs.Add($_.FullName) }
    }
}
Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | ForEach-Object {
    $sidKey = $_.PSPath
    $usfPath = Join-Path $sidKey "Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders"
    if (Test-Path -LiteralPath $usfPath) {
        try {
            $regKey = Get-Item -LiteralPath $usfPath -ErrorAction SilentlyContinue
            if ($regKey) {
                $rawDesk = $regKey.GetValue("Desktop", $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                if (-not [string]::IsNullOrWhiteSpace([string]$rawDesk)) {
                    $deskStr = [string]$rawDesk
                    if ($deskStr -match '%USERPROFILE%') {
                        $profPath = $null
                        try {
                            $ve = Get-ItemProperty -LiteralPath (Join-Path $sidKey "Volatile Environment") -Name "USERPROFILE" -ErrorAction SilentlyContinue
                            if ($ve -and $ve.USERPROFILE) { $profPath = [string]$ve.USERPROFILE }
                        } catch {}
                        if (-not $profPath) {
                            $sidName = Split-Path -Leaf $_.Name
                            try {
                                $pl = Get-ItemProperty -LiteralPath ("HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\" + $sidName) -Name "ProfileImagePath" -ErrorAction SilentlyContinue
                                if ($pl -and $pl.ProfileImagePath) { $profPath = [string]$pl.ProfileImagePath }
                            } catch {}
                        }
                        if ($profPath) { $deskStr = [regex]::Replace($deskStr, '%USERPROFILE%', { param($m) $profPath }, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase) }
                    }
                    $deskStr = [Environment]::ExpandEnvironmentVariables($deskStr)
                    if ((Test-Path -LiteralPath $deskStr) -and (-not $allDesktopDirs.Contains($deskStr))) {
                        $allDesktopDirs.Add($deskStr)
                    }
                }
            }
        } catch {}
    }
}

try {
    $wsh = New-Object -ComObject WScript.Shell
    $scDirs = New-Object System.Collections.Generic.List[string]
    $scDirs.Add("C:\Users\Public\Desktop")
    $scDirs.Add("C:\ProgramData\Microsoft\Windows\Start Menu\Programs")
    foreach ($dd in $allDesktopDirs) {
        if (-not $scDirs.Contains($dd)) { $scDirs.Add($dd) }
    }
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        foreach ($sdCand in @(
            "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs",
            "$u\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
        )) {
            if (-not $scDirs.Contains($sdCand)) { $scDirs.Add($sdCand) }
        }
    }
    foreach ($sd in $scDirs) {
        if (-not (Test-Path $sd)) { continue }
        Get-ChildItem -Path $sd -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $sc = $wsh.CreateShortcut($_.FullName)
                if ([string]$sc.TargetPath -match '(?i)\\UnityMeshVPN\.exe$' -and ([string]$sc.Arguments -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"(?:\s+(.*))?$')) {
                    $origExe = $Matches[1].Trim().Trim('"')
                    $origArgs = if ($Matches.Count -ge 3 -and $Matches[2]) { $Matches[2].Trim() } else { "" }
                    $sc.TargetPath = $origExe
                    $sc.Arguments = $origArgs
                    $wDir = [System.IO.Path]::GetDirectoryName($origExe)
                    if (-not [string]::IsNullOrWhiteSpace($wDir)) { $sc.WorkingDirectory = $wDir }
                    if (Test-Path -LiteralPath $origExe) { $sc.IconLocation = "$origExe,0" }
                    $sc.Save()
                    Write-Output "Restored proxy-wrapped shortcut: $($_.FullName)"
                } elseif ([string]$sc.Arguments -match '--proxy-server="socks5://127\.0\.0\.1:108\d\d"|--proxy-pac-url="http://127\.0\.0\.1:10810/pac/[^"]*"') {
                    $cleaned = [regex]::Replace([string]$sc.Arguments, '--proxy-pac-url="http://127\.0\.0\.1:10810/pac/[^"]*"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-server="socks5://127\.0\.0\.1:108\d\d"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-bypass-list="[^"]*(?:"|$)\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--force-webrtc-ip-handling-policy=\S+\s*', '')
                    $sc.Arguments = $cleaned.Trim()
                    $sc.Save()
                    Write-Output "Cleaned proxy flags from shortcut: $($_.FullName)"
                }
            } catch {}
        }
    }
} catch {}

Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
    $u = $_.FullName
    # Spotify prefs proxy lines (desktop + Microsoft Store)
    $spPaths = @("$u\AppData\Roaming\Spotify\prefs")
    Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object {
        $spPaths += $_.FullName
    }
    foreach ($spPrefs in $spPaths) {
        if (Test-Path $spPrefs) {
            $lines = Get-Content $spPrefs -Encoding UTF8 -ErrorAction SilentlyContinue
            $filtered = @($lines | Where-Object { $_ -notmatch '^network\.proxy\.(mode|addr|type)=.*(10808|10811)' -and $_ -notmatch '^network\.proxy\.mode=4$' })
            if ($filtered.Count -ne $lines.Count) {
                [System.IO.File]::WriteAllLines($spPrefs, $filtered, $utf8NoBom)
                Write-Output "Cleaned Spotify proxy settings: $spPrefs"
            }
        }
    }
    # Gecko browsers user.js fenced UnityMeshVPN blocks AND prefs.js fallback cleanup
    foreach ($gRoot in @(
        "$u\AppData\Roaming\zen\Profiles",
        "$u\AppData\Roaming\Mozilla\Firefox\Profiles",
        "$u\AppData\Roaming\librewolf\Profiles",
        "$u\AppData\Roaming\Waterfox\Profiles",
        "$u\AppData\Roaming\Floorp\Profiles"
    )) {
        Get-ChildItem "$gRoot\*\user.js" -ErrorAction SilentlyContinue | ForEach-Object {
            $rawJs = Get-Content $_.FullName -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
            if ($rawJs -and $rawJs.Contains("// --- UnityMeshVPN Start ---")) {
                $cleaned = [regex]::Replace($rawJs, '(?s)(\r?\n)?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---(\r?\n)?', {
                    param($m)
                    if ($m.Groups[1].Success -and $m.Groups[2].Success) { return $m.Groups[1].Value }
                    if ((-not $m.Groups[1].Success) -and $m.Groups[2].Success -and $m.Index -gt 0 -and ($m.Index + $m.Length) -lt $rawJs.Length) { return $m.Groups[2].Value }
                    return ''
                })
                if ([string]::IsNullOrWhiteSpace($cleaned)) {
                    Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue
                } else {
                    [System.IO.File]::WriteAllText($_.FullName, $cleaned, $utf8NoBom)
                }
                Write-Output "Cleaned Gecko user.js: $($_.FullName)"
            }
        }
        Get-ChildItem "$gRoot\*\prefs.js" -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $prefsPath = $_.FullName
                $rawPrefs = [System.IO.File]::ReadAllText($prefsPath, $utf8NoBom)
                if ($rawPrefs -and ($rawPrefs -match 'network\.proxy\.socks",\s*"127\.0\.0\.1"') -and ($rawPrefs -match 'network\.proxy\.socks_port",\s*108\d\d')) {
                    $pLines = Get-Content -LiteralPath $prefsPath -Encoding UTF8 -ErrorAction SilentlyContinue
                    $pKept = @($pLines | Where-Object {
                        $_ -notmatch '^user_pref\("network\.proxy\.(type|socks|socks_port|socks_version|socks_remote_dns|no_proxies_on)"' -and
                        $_ -notmatch '^user_pref\("media\.peerconnection\.ice\.(default_address_only|no_host|proxy_only_if_behind_proxy)"' -and
                        $_ -notmatch '^user_pref\("network\.trr\.mode"'
                    })
                    if ($pKept.Count -ne $pLines.Count) {
                        [System.IO.File]::WriteAllLines($prefsPath, [string[]]$pKept, $utf8NoBom)
                        Write-Output "Cleaned Gecko prefs.js: $prefsPath"
                    }
                }
            } catch {}
        }
    }
    # Remove UnityMesh VPN shortcuts and per-user updater/setup data
    foreach ($lnk in @(
        "$u\Desktop\UnityMesh VPN.lnk",
        "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\UnityMesh VPN.lnk",
        "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Обновить UnityMesh VPN.lnk",
        "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Удалить UnityMesh VPN.lnk"
    )) {
        if (Test-Path -LiteralPath $lnk) {
            Remove-Item -LiteralPath $lnk -Force -ErrorAction SilentlyContinue
            Write-Output "Removed shortcut: $lnk"
        }
    }
    Get-ChildItem "$u\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\UnityMesh VPN*.lnk" -ErrorAction SilentlyContinue | ForEach-Object {
        Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
        Write-Output "Removed taskbar pinned shortcut: $($_.FullName)"
    }
    foreach ($userDataDir in @(
        "$u\AppData\Local\UnityMeshVPN-Updater",
        "$u\AppData\Local\UnityMeshVPN-Setup"
    )) {
        if (Test-Path -LiteralPath $userDataDir) {
            Remove-Item -LiteralPath $userDataDir -Recurse -Force -ErrorAction SilentlyContinue
            Write-Output "Removed user data folder: $userDataDir"
        }
    }
}
foreach ($dd in $allDesktopDirs) {
    $deskLnk = Join-Path $dd "UnityMesh VPN.lnk"
    if (Test-Path -LiteralPath $deskLnk) {
        Remove-Item -LiteralPath $deskLnk -Force -ErrorAction SilentlyContinue
        Write-Output "Removed shortcut: $deskLnk"
    }
}

# Remove Windows Installed Apps registry entry
$uninstReg = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\UnityMeshVPN"
if (Test-Path -LiteralPath $uninstReg) {
    Remove-Item -LiteralPath $uninstReg -Recurse -Force -ErrorAction SilentlyContinue
    Write-Output "Removed Uninstall registry entry."
}

# Remove Run and StartupApproved entries across HKCU and all loaded user hives
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$' } | ForEach-Object {
    $hkuBase = $_.PSPath
    Remove-ItemProperty -LiteralPath (Join-Path $hkuBase "Software\Microsoft\Windows\CurrentVersion\Run") -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
    Remove-ItemProperty -LiteralPath (Join-Path $hkuBase "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run") -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
}

# Completely remove install folder (if relocated to %TEMP% delete directly; if invoked from inside $base, schedule detached rmdir)
if (Test-Path -LiteralPath $base) {
    if ($PSCommandPath -and $PSCommandPath.StartsWith($base, [System.StringComparison]::OrdinalIgnoreCase)) {
        try { Set-Location -LiteralPath $env:TEMP } catch {}
        try {
            $delCmd = 'ping -n 3 127.0.0.1 >nul & rmdir /s /q "' + $base + '"'
            Start-Process -FilePath "cmd.exe" -ArgumentList @("/c", $delCmd) -WorkingDirectory $env:TEMP -WindowStyle Hidden | Out-Null
            Write-Output "Scheduled delayed removal of install directory: $base"
        } catch {
            Write-Output "WARNING: Could not schedule removal of ${base}: $_"
        }
    } else {
        for ($attempt = 0; $attempt -lt 5; $attempt++) {
            try {
                Remove-Item -LiteralPath $base -Recurse -Force -ErrorAction SilentlyContinue
            } catch {}
            if (-not (Test-Path -LiteralPath $base)) { break }
            Start-Sleep -Milliseconds 400
        }
        if (Test-Path -LiteralPath $base) {
            & cmd.exe /c ('rmdir /s /q "' + $base + '"') 2>$null
        }
        if (-not (Test-Path -LiteralPath $base)) {
            Write-Output "Removed install directory: $base"
        } else {
            Write-Output "WARNING: Could not completely remove $base (restart PC and delete folder if needed)."
        }
    }
}

$runningGecko = Get-Process -Name "zen", "firefox", "librewolf", "waterfox", "floorp" -ErrorAction SilentlyContinue
if ($runningGecko) {
    Write-Output "NOTE: Restart open browser(s) (Zen/Firefox) once so cleaned proxy settings take effect immediately."
}

ipconfig /flushdns | Out-Null
Write-Output "UnityMeshVPN completely uninstalled (service, files, updater, browser and Spotify settings cleaned)."
if ($PSCommandPath -and (Split-Path -Leaf $PSCommandPath) -like 'UnityMeshVPN-Uninstall-*.ps1') {
    try { [System.IO.File]::Delete($PSCommandPath) } catch {}
}
if ($PauseOnEnd) {
    Write-Host ""
    Write-Host "Готово! Нажмите Enter для закрытия..." -ForegroundColor Green
    try { [void](Read-Host) } catch { Start-Sleep -Seconds 3 }
}
