@echo off
chcp 65001 >nul
setlocal
title UnityMesh VPN Uninstall
set "UM_BAT_DIR=%~dp0"
set "UM_ARGS=%*"
set "SELF_BAT=%~f0"
cd /d "%TEMP%"
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$s=[IO.File]::ReadAllText($env:SELF_BAT,[Text.Encoding]::UTF8);$m='#__UM_'+'PS_BEGIN__';$i=$s.IndexOf($m);if($i -lt 0){exit 99};& ([ScriptBlock]::Create($s.Substring($i+$m.Length)))"
exit /b %ERRORLEVEL%
#__UM_PS_BEGIN__
$ErrorActionPreference = 'Continue'
$OutputEncoding = [System.Text.Encoding]::UTF8
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}

$argsStr = [string]$env:UM_ARGS
$silent  = ($argsStr -match '(?i)--silent')
$dry     = ($argsStr -match '(?i)--dry-run')
$batDir  = ([string]$env:UM_BAT_DIR).TrimEnd([char]92)
$base    = 'C:\Users\Public\Documents\UnityMeshVPN'
$cands   = @(
    (Join-Path $base 'uninstall-admin.ps1'),
    (Join-Path $batDir 'uninstall-admin.ps1'),
    (Join-Path $batDir 'payload\uninstall-admin.ps1')
)
$src = $null
foreach ($c in $cands) {
    if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) { $src = $c; break }
}
if ($dry) {
    Write-Host ('DRY_RUN src=' + [string]$src)
    exit 0
}

Write-Host '=== UnityMesh VPN: Full Uninstall ===' -ForegroundColor Cyan
Write-Host 'Preparing full cleanup (confirm UAC prompt)...'
Get-Process -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue

$tmp = Join-Path $env:TEMP ('UnityMeshVPN-Uninstall-' + [Guid]::NewGuid().ToString('N') + '.ps1')
if ($src) {
    Copy-Item -LiteralPath $src -Destination $tmp -Force
} else {
    $fb = @'
param([switch]$PauseOnEnd)
$ErrorActionPreference = 'Continue'
$base = 'C:\Users\Public\Documents\UnityMeshVPN'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
Get-Process -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$svc = Get-Service -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue
if ($svc) {
    if ($svc.Status -ne 'Stopped') {
        Stop-Service -Name 'UnityMeshVPN' -Force -ErrorAction SilentlyContinue
        try { $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(8)) } catch {}
    }
    & sc.exe delete UnityMeshVPN | Out-Null
}
$t = Get-ScheduledTask -TaskName 'UnityMeshVPN' -ErrorAction SilentlyContinue
if ($t) {
    Stop-ScheduledTask -TaskName 'UnityMeshVPN' -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName 'UnityMeshVPN' -Confirm:$false -ErrorAction SilentlyContinue
}
Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -eq "$base\UnityMeshService.exe" -or
    $_.ExecutablePath -eq "$base\UnityMeshVPN.exe" -or
    $_.ExecutablePath -eq "$base\bin\xray.exe" -or
    $_.ExecutablePath -eq "$base\bin\sing-box.exe" -or
    ($_.Name -eq 'powershell.exe' -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\(run-vpn|logs\\geodata-worker)\.ps1'))
} | ForEach-Object {
    if ($_.ProcessId -ne $PID) { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}
Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq 'UnityMeshDiscord' } | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue
foreach ($pk in @(
    'HKLM:\SOFTWARE\Policies\Microsoft\Edge',
    'HKLM:\SOFTWARE\Policies\Google\Chrome',
    'HKLM:\SOFTWARE\Policies\BraveSoftware\Brave',
    'HKLM:\SOFTWARE\Policies\Vivaldi',
    'HKLM:\SOFTWARE\Policies\Chromium'
)) {
    $o = Get-ItemProperty -Path $pk -Name 'ProxySettings' -ErrorAction SilentlyContinue
    $r1 = Get-ItemProperty -Path $pk -Name 'WebRtcIPHandling' -ErrorAction SilentlyContinue
    $r2 = Get-ItemProperty -Path $pk -Name 'WebRtcLocalhostIpHandling' -ErrorAction SilentlyContinue
    $d1 = Get-ItemProperty -Path $pk -Name 'DnsOverHttpsMode' -ErrorAction SilentlyContinue
    $isP = ($o -and [string]$o.ProxySettings -match '127\.0\.0\.1:108\d\d')
    $isR = (($d1 -and [string]$d1.DnsOverHttpsMode -eq 'off') -and (($r1 -and [string]$r1.WebRtcIPHandling -eq 'disable_non_proxied_udp') -or ($r2 -and [string]$r2.WebRtcLocalhostIpHandling -eq 'disable_non_proxied_udp')))
    if ($isP -or $isR) {
        if ($isP) { Remove-ItemProperty -Path $pk -Name 'ProxySettings' -ErrorAction SilentlyContinue }
        Remove-ItemProperty -Path $pk -Name 'WebRtcIPHandling', 'WebRtcLocalhostIpHandling', 'DnsOverHttpsMode' -ErrorAction SilentlyContinue
    }
}
$wvKey = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
if (Test-Path -LiteralPath $wvKey) {
    $wvItem = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue
    if ($wvItem) {
        foreach ($propName in @($wvItem.GetValueNames())) {
            if ([string]::IsNullOrWhiteSpace($propName)) { continue }
            if ([string]$wvItem.GetValue($propName) -match '127\.0\.0\.1:10[89]\d\d') {
                Remove-ItemProperty -LiteralPath $wvKey -Name $propName -ErrorAction SilentlyContinue
            }
        }
    }
}
$allDesktops = New-Object System.Collections.Generic.List[string]
Get-ChildItem 'C:\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object {
    $u = $_.FullName
    foreach ($d in @("$u\Desktop", "$u\OneDrive\Desktop")) {
        if ((Test-Path -LiteralPath $d) -and (-not $allDesktops.Contains($d))) { $allDesktops.Add($d) }
    }
    Get-ChildItem "$u\OneDrive - *\Desktop" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        if (-not $allDesktops.Contains($_.FullName)) { $allDesktops.Add($_.FullName) }
    }
}
try {
    $wsh = New-Object -ComObject WScript.Shell
    $scDirs = New-Object System.Collections.Generic.List[string]
    $scDirs.Add('C:\Users\Public\Desktop')
    $scDirs.Add('C:\ProgramData\Microsoft\Windows\Start Menu\Programs')
    foreach ($dd in $allDesktops) { if (-not $scDirs.Contains($dd)) { $scDirs.Add($dd) } }
    Get-ChildItem 'C:\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        foreach ($sd in @("$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs", "$u\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")) {
            if (Test-Path -LiteralPath $sd) { $scDirs.Add($sd) }
        }
    }
    foreach ($sd in $scDirs) {
        if (-not (Test-Path -LiteralPath $sd)) { continue }
        Get-ChildItem -Path $sd -Filter '*.lnk' -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $sc = $wsh.CreateShortcut($_.FullName)
                if ([string]$sc.TargetPath -match '(?i)\\UnityMeshVPN\.exe$' -and ([string]$sc.Arguments -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"(?:\s+(.*))?$')) {
                    $origExe = $Matches[1].Trim().Trim('"')
                    $origArgs = if ($Matches.Count -ge 3 -and $Matches[2]) { $Matches[2].Trim() } else { '' }
                    $sc.TargetPath = $origExe
                    $sc.Arguments = $origArgs
                    $wDir = [System.IO.Path]::GetDirectoryName($origExe)
                    if (-not [string]::IsNullOrWhiteSpace($wDir)) { $sc.WorkingDirectory = $wDir }
                    if (Test-Path -LiteralPath $origExe) { $sc.IconLocation = "$origExe,0" }
                    $sc.Save()
                } elseif ([string]$sc.Arguments -match '--proxy-server="socks5://127\.0\.0\.1:108\d\d"|--proxy-pac-url="http://127\.0\.0\.1:10810/pac/[^"]*"') {
                    $cleaned = [regex]::Replace([string]$sc.Arguments, '--proxy-pac-url="http://127\.0\.0\.1:10810/pac/[^"]*"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-server="socks5://127\.0\.0\.1:108\d\d"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-bypass-list="[^"]*(?:"|$)\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--force-webrtc-ip-handling-policy=\S+\s*', '')
                    $sc.Arguments = $cleaned.Trim()
                    $sc.Save()
                }
            } catch {}
        }
    }
} catch {}
Get-ChildItem 'C:\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object {
    $u = $_.FullName
    $spPaths = @("$u\AppData\Roaming\Spotify\prefs")
    Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object { $spPaths += $_.FullName }
    foreach ($sp in $spPaths) {
        if (Test-Path -LiteralPath $sp) {
            $ls = Get-Content -LiteralPath $sp -Encoding UTF8 -ErrorAction SilentlyContinue
            $fl = @($ls | Where-Object { $_ -notmatch '^network\.proxy\.(mode|addr|type)=.*(10808|10811)' -and $_ -notmatch '^network\.proxy\.mode=4$' })
            if ($fl.Count -ne $ls.Count) { [System.IO.File]::WriteAllLines($sp, $fl, $utf8NoBom) }
        }
    }
    foreach ($gRoot in @("$u\AppData\Roaming\zen\Profiles", "$u\AppData\Roaming\Mozilla\Firefox\Profiles", "$u\AppData\Roaming\librewolf\Profiles", "$u\AppData\Roaming\Waterfox\Profiles", "$u\AppData\Roaming\Floorp\Profiles")) {
        Get-ChildItem "$gRoot\*\user.js" -ErrorAction SilentlyContinue | ForEach-Object {
            $rj = Get-Content -LiteralPath $_.FullName -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
            if ($rj -and $rj.Contains('// --- UnityMeshVPN Start ---')) {
                $cj = [regex]::Replace($rj, '(?s)(\r?\n)?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---(\r?\n)?', {
                    param($m)
                    if ($m.Groups[1].Success -and $m.Groups[2].Success) { return $m.Groups[1].Value }
                    if ((-not $m.Groups[1].Success) -and $m.Groups[2].Success -and $m.Index -gt 0 -and ($m.Index + $m.Length) -lt $rj.Length) { return $m.Groups[2].Value }
                    return ''
                })
                if ([string]::IsNullOrWhiteSpace($cj)) { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
                else { [System.IO.File]::WriteAllText($_.FullName, $cj, $utf8NoBom) }
            }
        }
        Get-ChildItem "$gRoot\*\prefs.js" -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $pp = $_.FullName
                $rp = [System.IO.File]::ReadAllText($pp, $utf8NoBom)
                if ($rp -and ($rp -match 'network\.proxy\.socks",\s*"127\.0\.0\.1"') -and ($rp -match 'network\.proxy\.socks_port",\s*108\d\d')) {
                    $pl = Get-Content -LiteralPath $pp -Encoding UTF8 -ErrorAction SilentlyContinue
                    $pk2 = @($pl | Where-Object {
                        $_ -notmatch '^user_pref\("network\.proxy\.(type|socks|socks_port|socks_version|socks_remote_dns|no_proxies_on)"' -and
                        $_ -notmatch '^user_pref\("media\.peerconnection\.ice\.(default_address_only|no_host|proxy_only_if_behind_proxy)"' -and
                        $_ -notmatch '^user_pref\("network\.trr\.mode"'
                    })
                    if ($pk2.Count -ne $pl.Count) { [System.IO.File]::WriteAllLines($pp, [string[]]$pk2, $utf8NoBom) }
                }
            } catch {}
        }
    }
    foreach ($lk in @(
        "$u\Desktop\UnityMesh VPN.lnk",
        "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\UnityMesh VPN.lnk",
        "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Обновить UnityMesh VPN.lnk",
        "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Удалить UnityMesh VPN.lnk"
    )) {
        if (Test-Path -LiteralPath $lk) { Remove-Item -LiteralPath $lk -Force -ErrorAction SilentlyContinue }
    }
    Get-ChildItem "$u\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\UnityMesh VPN*.lnk" -ErrorAction SilentlyContinue | ForEach-Object {
        Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
    }
    foreach ($ud in @("$u\AppData\Local\UnityMeshVPN-Updater", "$u\AppData\Local\UnityMeshVPN-Setup")) {
        if (Test-Path -LiteralPath $ud) { Remove-Item -LiteralPath $ud -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
foreach ($dd in $allDesktops) {
    $dl = Join-Path $dd 'UnityMesh VPN.lnk'
    if (Test-Path -LiteralPath $dl) { Remove-Item -LiteralPath $dl -Force -ErrorAction SilentlyContinue }
}
Remove-Item -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\UnityMeshVPN' -Recurse -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue
Get-ChildItem 'Registry::HKEY_USERS' -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$' } | ForEach-Object {
    Remove-ItemProperty -LiteralPath (Join-Path $_.PSPath 'Software\Microsoft\Windows\CurrentVersion\Run') -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue
    Remove-ItemProperty -LiteralPath (Join-Path $_.PSPath 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run') -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue
}
if (Test-Path -LiteralPath $base) {
    Start-Sleep -Milliseconds 400
    Remove-Item -LiteralPath $base -Recurse -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $base) { & cmd.exe /c ('rmdir /s /q "' + $base + '"') 2>$null }
}
ipconfig /flushdns | Out-Null
Write-Host 'UnityMeshVPN removed.' -ForegroundColor Green
if ($PSCommandPath -and (Test-Path -LiteralPath $PSCommandPath)) { try { [System.IO.File]::Delete($PSCommandPath) } catch {} }
if ($PauseOnEnd) { Write-Host 'Press Enter to close...'; try { [void](Read-Host) } catch { Start-Sleep 3 } }
'@
    [System.IO.File]::WriteAllText($tmp, $fb, (New-Object System.Text.UTF8Encoding($true)))
}

$arg = '-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $tmp + [char]34 + $(if (-not $silent) { ' -PauseOnEnd' } else { '' })
try {
    $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -WorkingDirectory $env:TEMP -ArgumentList $arg
    $rc = $p.ExitCode
} catch {
    Write-Host ('UAC cancelled or failed: ' + $_.Exception.Message) -ForegroundColor Red
    if ($tmp -and (Test-Path -LiteralPath $tmp)) { try { [System.IO.File]::Delete($tmp) } catch {} }
    $rc = 1
}
if ($rc -ne 0 -and -not $silent) {
    Write-Host 'Press Enter to close...'
    try { [void](Read-Host) } catch { Start-Sleep 3 }
}
exit $rc
