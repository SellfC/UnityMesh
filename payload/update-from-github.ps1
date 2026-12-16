param(
    [switch]$CheckOnly,
    [switch]$Force,
    [switch]$NoPause,
    [switch]$Full,
    [switch]$Silent
)

if ($Silent) { $NoPause = $true }

function Write-UpdProgress([int]$pct, [string]$msg) {
    if (-not $Silent) { return }
    try {
        [Console]::Out.WriteLine(("UM_PROGRESS|" + $pct + "|" + ($msg -replace '[\r\n|]', ' ')))
        [Console]::Out.Flush()
    } catch {}
}

function Write-UpdDone([string]$ver) {
    if (-not $Silent) { return }
    try {
        [Console]::Out.WriteLine(("UM_DONE|" + $ver))
        [Console]::Out.Flush()
    } catch {}
}

function Write-UpdError([string]$msg) {
    if (-not $Silent) { return }
    try {
        [Console]::Out.WriteLine(("UM_ERROR|" + ($msg -replace '[\r\n|]', ' ')))
        [Console]::Out.Flush()
    } catch {}
}

$ErrorActionPreference = 'Continue'
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $OutputEncoding = [System.Text.Encoding]::UTF8
} catch {}

$ghRepo       = "SellfC/UnityMesh"
$ghBranch     = "main"
$baseDir      = "C:\Users\Public\Documents\UnityMeshVPN"
$localVerPath = Join-Path $baseDir "version.txt"
$updaterBat   = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater\Update-UnityMeshVPN.bat"
$workDir      = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater\work"

function Normalize-VersionString([string]$raw) {
    if ([string]::IsNullOrWhiteSpace($raw)) { return "" }
    $v = $raw.Trim().TrimStart('v', 'V')
    if ($v -match '^\d+\.\d+$') { $v = "$v.0" }
    return $v
}

function Get-LocalVersion([string]$path = $localVerPath) {
    try {
        if (-not (Test-Path -LiteralPath $path)) { return "0.0.0" }
        $raw = [System.IO.File]::ReadAllText($path, [System.Text.Encoding]::UTF8)
        $norm = Normalize-VersionString $raw
        if ($norm -match '^\d+\.\d+\.\d+(\.\d+)?$') {
            return $norm
        }
    } catch {}
    return "0.0.0"
}

function Get-SavedGitHubToken([string]$batPath = $updaterBat) {
    try {
        if (-not (Test-Path -LiteralPath $batPath)) { return "" }
        $lines = [System.IO.File]::ReadAllLines($batPath, [System.Text.Encoding]::UTF8)
        foreach ($line in $lines) {
            if ($line -match '^\s*set\s+"GH_TOKEN=([^"]+)"') {
                $tok = $Matches[1].Trim()
                if (-not [string]::IsNullOrWhiteSpace($tok) -and $tok -ne "PASTE_YOUR_READONLY_GITHUB_TOKEN_HERE") {
                    return $tok
                }
            }
        }
    } catch {}
    return ""
}

function Compare-AppVersions([string]$localVer, [string]$remoteVer) {
    $lNorm = Normalize-VersionString $localVer
    $rNorm = Normalize-VersionString $remoteVer
    [System.Version]$lv = $null
    [System.Version]$rv = $null
    if ([System.Version]::TryParse($lNorm, [ref]$lv) -and [System.Version]::TryParse($rNorm, [ref]$rv)) {
        return ($rv -gt $lv)
    }
    return ($rNorm -ne $lNorm)
}

function Test-LocalProxyListening([string]$hostIp = "127.0.0.1", [int]$port = 10813, [int]$timeoutMs = 150) {
    $tcp = $null
    $iar = $null
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $iar = $tcp.BeginConnect($hostIp, $port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne($timeoutMs, $false)) {
            $tcp.EndConnect($iar)
            return $true
        }
    } catch {}
    finally {
        if ($null -ne $iar -and $null -ne $iar.AsyncWaitHandle) { try { $iar.AsyncWaitHandle.Close() } catch {} }
        if ($tcp) {
            try { $tcp.Close() } catch {}
        }
    }
    return $false
}

function Get-CurlProxyOrder {
    if (Test-LocalProxyListening "127.0.0.1" 10813 150) {
        return @(
            @{ Args = @("-x", "http://127.0.0.1:10813"); Proxy = "http://127.0.0.1:10813"; Extra = @(); Label = "через VPN-прокси 127.0.0.1:10813"; IsProxy = $true },
            @{ Args = @("-4"); Proxy = ""; Extra = @("-4"); Label = "напрямую (IPv4)"; IsProxy = $false },
            @{ Args = @(); Proxy = ""; Extra = @(); Label = "напрямую"; IsProxy = $false }
        )
    }
    return @(
        @{ Args = @("-4"); Proxy = ""; Extra = @("-4"); Label = "напрямую (IPv4)"; IsProxy = $false },
        @{ Args = @(); Proxy = ""; Extra = @(); Label = "напрямую"; IsProxy = $false }
    )
}

function Test-CurlParallelSupport {
    try {
        $verOut = & curl.exe --version 2>$null
        if ($LASTEXITCODE -eq 0 -and $verOut) {
            $first = (@($verOut)[0] | Out-String).Trim()
            if ($first -match 'curl\s+(\d+)\.(\d+)') {
                $maj = [int]$Matches[1]
                $min = [int]$Matches[2]
                return (($maj -gt 7) -or ($maj -eq 7 -and $min -ge 66))
            }
        }
    } catch {}
    return $false
}

function New-CurlAuthConfigFile([string]$token) {
    New-Item -ItemType Directory -Force -Path $workDir | Out-Null
    $cfgPath = Join-Path $workDir ("curl_auth_" + [Guid]::NewGuid().ToString("N") + ".cfg")
    $safeTok = ($token -replace '[\r\n"\\]', '')
    [System.IO.File]::WriteAllText($cfgPath, ("header = `"Authorization: Bearer " + $safeTok + "`"`r`n"), (New-Object System.Text.UTF8Encoding($false)))
    return $cfgPath
}

function Get-RemoteVersion([string]$token) {
    if ([string]::IsNullOrWhiteSpace($token)) { return "" }
    $url = "https://api.github.com/repos/$ghRepo/contents/payload/version.txt?ref=$ghBranch"
    $authCfg = New-CurlAuthConfigFile $token
    try {
        foreach ($route in @(Get-CurlProxyOrder)) {
            try {
                $curlArgs = @("-fsSL", "--retry", "1", "--connect-timeout", "10", "--max-time", "15", "-K", $authCfg) + $route.Args + @(
                    "-H", "Accept: application/vnd.github.raw+json",
                    "-H", "User-Agent: UnityMeshVPN-Updater",
                    "-H", "Cache-Control: no-cache",
                    $url
                )
                $out = & curl.exe @curlArgs 2>$null
                if ($LASTEXITCODE -eq 0 -and $out) {
                    $joined = (@($out) -join "`n").Trim()
                    $norm = Normalize-VersionString $joined
                    if ($norm -match '^\d+\.\d+\.\d+(\.\d+)?$') {
                        return $norm
                    }
                }
            } catch {}
        }
    } finally {
        if (Test-Path -LiteralPath $authCfg) { Remove-Item -LiteralPath $authCfg -Force -ErrorAction SilentlyContinue }
    }
    return ""
}

function Get-GitBlobSha([string]$filePath) {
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

function Get-GitHubRepoTree([string]$token) {
    if ([string]::IsNullOrWhiteSpace($token)) { return $null }
    $url = "https://api.github.com/repos/$ghRepo/git/trees/${ghBranch}?recursive=1"
    $authCfg = New-CurlAuthConfigFile $token
    try {
        foreach ($route in @(Get-CurlProxyOrder)) {
            try {
                $curlArgs = @("-fsSL", "--retry", "1", "--connect-timeout", "10", "--max-time", "20", "-K", $authCfg) + $route.Args + @(
                    "-H", "Accept: application/vnd.github+json",
                    "-H", "User-Agent: UnityMeshVPN-Updater",
                    "-H", "Cache-Control: no-cache",
                    $url
                )
                $out = & curl.exe @curlArgs 2>$null
                if ($LASTEXITCODE -eq 0 -and $out) {
                    $treeObj = (@($out) -join "`n") | ConvertFrom-Json
                    if ($treeObj -and (-not $treeObj.truncated) -and $treeObj.tree) {
                        $blobs = @($treeObj.tree | Where-Object { $_.type -eq "blob" })
                        return ,$blobs
                    }
                }
            } catch {}
        }
    } finally {
        if (Test-Path -LiteralPath $authCfg) { Remove-Item -LiteralPath $authCfg -Force -ErrorAction SilentlyContinue }
    }
    return $null
}

function Get-BranchCommitSha([string]$token) {
    if ([string]::IsNullOrWhiteSpace($token)) { return $ghBranch }
    $url = "https://api.github.com/repos/$ghRepo/commits/$ghBranch"
    $authCfg = New-CurlAuthConfigFile $token
    try {
        foreach ($route in @(Get-CurlProxyOrder)) {
            try {
                $curlArgs = @("-fsSL", "--retry", "1", "--connect-timeout", "8", "--max-time", "12", "-K", $authCfg) + $route.Args + @(
                    "-H", "Accept: application/vnd.github.sha",
                    "-H", "User-Agent: UnityMeshVPN-Updater",
                    "-H", "Cache-Control: no-cache",
                    $url
                )
                $out = & curl.exe @curlArgs 2>$null
                if ($LASTEXITCODE -eq 0 -and $out) {
                    $sha = ((@($out) -join "").Trim())
                    if ($sha -match '^[0-9a-fA-F]{40}$') {
                        return $sha
                    }
                }
            } catch {}
        }
    } finally {
        if (Test-Path -LiteralPath $authCfg) { Remove-Item -LiteralPath $authCfg -Force -ErrorAction SilentlyContinue }
    }
    return $ghBranch
}

function Download-GitBlobsBatch([array]$items, [string]$token, [string]$rawRef = "", [long]$expectedBytes = 0) {
    if (-not $items -or $items.Count -eq 0) { return $true }
    if ($items.Count -gt 35) { return $false }

    if ([string]::IsNullOrWhiteSpace($rawRef)) {
        $rawRef = Get-BranchCommitSha $token
    }

    foreach ($it in $items) {
        $parent = Split-Path -Parent $it.DestPath
        if ($parent -and (-not (Test-Path -LiteralPath $parent))) {
            New-Item -ItemType Directory -Force -Path $parent | Out-Null
        }
    }

    $dlDir = Join-Path $workDir ("dl_batch_" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $dlDir | Out-Null

    $routes = @(Get-CurlProxyOrder)
    $safeTok = ($token -replace '[\r\n"\\]', '')
    $parallelArgs = if (Test-CurlParallelSupport) { @("--parallel", "--parallel-max", "6") } else { @() }
    $sourceModes = @("raw", "blob")

    try {
        for ($i = 0; $i -lt $routes.Count; $i++) {
            $route = $routes[$i]
            foreach ($mode in $sourceModes) {
                $cfgLines = New-Object System.Collections.Generic.List[string]
                $partMap = New-Object System.Collections.Generic.List[object]
                for ($idx = 0; $idx -lt $items.Count; $idx++) {
                    $it = $items[$idx]
                    $partName = ("item_{0:D4}.part" -f $idx)
                    $partPath = Join-Path $dlDir $partName
                    try { if ([System.IO.File]::Exists($partPath)) { [System.IO.File]::Delete($partPath) } } catch {}
                    $partMap.Add(@{ Item = $it; PartName = $partName; PartPath = $partPath })

                    if ($idx -gt 0) { $cfgLines.Add("next") }
                    $cfgLines.Add('silent')
                    $cfgLines.Add('show-error')
                    $cfgLines.Add('fail')
                    $cfgLines.Add('location')
                    $cfgLines.Add('retry = 1')
                    $cfgLines.Add('connect-timeout = 12')
                    $cfgLines.Add('max-time = 90')
                    if ($i -lt ($routes.Count - 1) -or $mode -eq "raw") {
                        $cfgLines.Add('speed-limit = 16384')
                        $cfgLines.Add('speed-time = 15')
                    } else {
                        $cfgLines.Add('speed-limit = 4096')
                        $cfgLines.Add('speed-time = 25')
                    }
                    $cfgLines.Add(('header = "Authorization: Bearer ' + $safeTok + '"'))
                    $cfgLines.Add('header = "User-Agent: UnityMeshVPN-Updater"')
                    if ($mode -eq "raw" -and $it.Path) {
                        $cfgLines.Add(('url = "https://raw.githubusercontent.com/' + $ghRepo + '/' + $rawRef + '/' + $it.Path + '"'))
                    } else {
                        $cfgLines.Add('header = "Accept: application/vnd.github.raw+json"')
                        $cfgLines.Add(('url = "https://api.github.com/repos/' + $ghRepo + '/git/blobs/' + $it.Sha + '"'))
                    }
                    if ($route.Proxy) { $cfgLines.Add(('proxy = "' + $route.Proxy + '"')) }
                    $cfgLines.Add(('output = "' + $partName + '"'))
                }

                $cfgName = "batch.cfg"
                $cfgPath = Join-Path $dlDir $cfgName
                [System.IO.File]::WriteAllLines($cfgPath, $cfgLines.ToArray(), [System.Text.Encoding]::ASCII)

                $cliArgs = @($route.Extra) + $parallelArgs + @("-K", $cfgName)
                $psi = New-Object System.Diagnostics.ProcessStartInfo
                $psi.FileName = "curl.exe"
                $psi.Arguments = ($cliArgs -join " ")
                $psi.WorkingDirectory = $dlDir
                $psi.UseShellExecute = $false
                $psi.RedirectStandardError = $true
                $psi.CreateNoWindow = $true
                $p = $null
                $allOk = $false
                try {
                    $p = [System.Diagnostics.Process]::Start($psi)
                    if ($null -eq $p) { continue }
                    $errTask = $p.StandardError.ReadToEndAsync()
                    $totalExpected = $expectedBytes
                    if ($totalExpected -le 0) {
                        foreach ($pm in $partMap) {
                            try { $totalExpected += [long]$pm.Item.Size } catch {}
                        }
                    }
                    $lastPctSent = -1
                    while (-not $p.WaitForExit(140)) {
                        if ($totalExpected -gt 0) {
                            [long]$curBytes = 0
                            foreach ($pm in $partMap) {
                                try {
                                    if ([System.IO.File]::Exists($pm.PartPath)) {
                                        $curBytes += (New-Object System.IO.FileInfo($pm.PartPath)).Length
                                    }
                                } catch {}
                            }
                            if ($curBytes -gt 0) {
                                $frac = [Math]::Min(1.0, ([double]$curBytes) / ([double]$totalExpected))
                                $pctNow = 40 + [int][Math]::Round($frac * 38.0)
                                if ($pctNow -gt $lastPctSent) {
                                    $lastPctSent = $pctNow
                                    $curKb = [Math]::Max(1, [int][Math]::Floor($curBytes / 1024.0))
                                    $totKb = [Math]::Max(1, [int][Math]::Ceiling($totalExpected / 1024.0))
                                    if ($curKb -gt $totKb) { $curKb = $totKb }
                                    Write-UpdProgress $pctNow ("Загрузка обновления (" + $curKb + " / " + $totKb + " КБ)...")
                                }
                            }
                        }
                    }
                    try { $null = $errTask.GetAwaiter().GetResult() } catch {}
                    $allOk = ($p.ExitCode -eq 0)
                } finally {
                    if ($null -ne $p) { try { $p.Dispose() } catch {} }
                    try { if ([System.IO.File]::Exists($cfgPath)) { [System.IO.File]::Delete($cfgPath) } } catch {}
                }

                Write-UpdProgress 82 "Проверка целостности файлов..."

                if ($allOk) {
                    foreach ($pm in $partMap) {
                        if ((Get-GitBlobSha $pm.PartPath) -ne $pm.Item.Sha) {
                            $allOk = $false
                            break
                        }
                    }
                }

                if ($allOk) {
                    foreach ($pm in $partMap) {
                        [System.IO.File]::Copy($pm.PartPath, $pm.Item.DestPath, $true)
                    }
                    return $true
                }

                foreach ($pm in $partMap) {
                    try { if ([System.IO.File]::Exists($pm.PartPath)) { [System.IO.File]::Delete($pm.PartPath) } } catch {}
                }
            }
        }
    } finally {
        try { if ([System.IO.Directory]::Exists($dlDir)) { [System.IO.Directory]::Delete($dlDir, $true) } } catch {}
    }
    return $false
}

function Invoke-IncrementalUpdate([string]$token) {
    if ($Full) { return "FALLBACK" }
    foreach ($reqFile in @("bin\xray.exe", "bin\sing-box.exe", "bin\wintun.dll", "run-vpn.ps1", "install-admin.ps1", "UnityMeshVPN.exe", "auth.token")) {
        if (-not (Test-Path -LiteralPath (Join-Path $baseDir $reqFile) -PathType Leaf)) {
            return "FALLBACK"
        }
    }

    Write-UpdProgress 15 "Проверка файлов на GitHub..."
    $tree = Get-GitHubRepoTree $token
    if (-not $tree -or $tree.Count -eq 0) { return "FALLBACK" }
    Write-UpdProgress 28 "Сравнение локальных файлов..."

    $cachedShas = @{}
    $cfgShasPath = Join-Path $baseDir "config-shas.json"
    try {
        if (Test-Path -LiteralPath $cfgShasPath -PathType Leaf) {
            $parsedShas = (Get-Content -LiteralPath $cfgShasPath -Raw -Encoding UTF8) | ConvertFrom-Json
            if ($parsedShas) {
                foreach ($prop in $parsedShas.PSObject.Properties) {
                    $cachedShas[[string]$prop.Name] = [string]$prop.Value
                }
            }
        }
    } catch {}

    $changed = New-Object System.Collections.Generic.List[object]
    [long]$totalBytes = 0
    foreach ($entry in $tree) {
        $p = [string]$entry.path
        if (-not ($p.StartsWith("payload/") -and (-not $p.StartsWith("payload/src/")))) { continue }
        $rel = $p.Substring(8).Replace("/", "\")
        $localPath = Join-Path $baseDir $rel
        if (($p -eq "payload/bin/geosite.dat" -or $p -eq "payload/bin/geoip.dat") -and
            (Test-Path -LiteralPath (Join-Path $baseDir "geodata-lastcheck.txt")) -and
            (Test-Path -LiteralPath $localPath -PathType Leaf) -and
            ((Get-Item -LiteralPath $localPath).Length -gt 500000)) {
            continue
        }
        $localSha = Get-GitBlobSha $localPath
        if ([string]::IsNullOrWhiteSpace($localSha) -and (Test-Path -LiteralPath $localPath -PathType Leaf) -and $cachedShas.ContainsKey($p)) {
            $localSha = $cachedShas[$p]
        }
        if ($localSha -ne [string]$entry.sha) {
            [long]$sz = 0
            if ($entry.size) { $sz = [long]$entry.size }
            $totalBytes += $sz
            $changed.Add(@{
                Path = $p
                Rel  = $rel
                Sha  = [string]$entry.sha
                Size = $sz
            })
        }
    }

    if ($changed.Count -eq 0) {
        Write-Host ""
        Write-Host "Все файлы уже совпадают с GitHub (обновление не требуется)." -ForegroundColor Green
        return "DONE"
    }
    if ($changed.Count -gt 30) {
        return "FALLBACK"
    }

function Sync-VersionedAppIconShortcuts([string]$basePath) {
    try {
        $srcIco = Join-Path $basePath "app.ico"
        if (-not (Test-Path -LiteralPath $srcIco)) { return }
        $bytes = [System.IO.File]::ReadAllBytes($srcIco)
        $sha = [System.Security.Cryptography.SHA256]::Create()
        try {
            $hashBytes = $sha.ComputeHash($bytes)
        } finally {
            $sha.Dispose()
        }
        $sha8 = ([BitConverter]::ToString($hashBytes, 0, 4)).Replace("-", "").ToLowerInvariant()
        $iconsDir = Join-Path (Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater") "icons"
        New-Item -ItemType Directory -Force -Path $iconsDir | Out-Null
        $verIco = Join-Path $iconsDir ("app-" + $sha8 + ".ico")
        if ((-not (Test-Path -LiteralPath $verIco)) -or ((Get-Item -LiteralPath $verIco).Length -ne $bytes.Length)) {
            [System.IO.File]::WriteAllBytes($verIco, $bytes)
        }
        Get-ChildItem -LiteralPath $iconsDir -Filter "app-*.ico" -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_.FullName -ne $verIco) {
                Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
            }
        }
        $desiredLoc = "$verIco,0"
        $ws = New-Object -ComObject WScript.Shell
        $targets = New-Object System.Collections.Generic.List[string]
        $desktopDir = [Environment]::GetFolderPath("Desktop")
        $progDir = [Environment]::GetFolderPath("Programs")
        if ($desktopDir) { $targets.Add((Join-Path $desktopDir "UnityMesh VPN.lnk")) }
        if ($progDir) {
            $targets.Add((Join-Path $progDir "UnityMesh VPN.lnk"))
            $targets.Add((Join-Path $progDir "Обновить UnityMesh VPN.lnk"))
            $targets.Add((Join-Path $progDir "Удалить UnityMesh VPN.lnk"))
        }
        $pinnedDir = Join-Path $env:APPDATA "Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
        if (Test-Path -LiteralPath $pinnedDir) {
            Get-ChildItem -LiteralPath $pinnedDir -Filter "*.lnk" -ErrorAction SilentlyContinue | ForEach-Object {
                $targets.Add($_.FullName)
            }
        }
        $changedLnk = $false
        foreach ($lnk in $targets) {
            if ([string]::IsNullOrWhiteSpace($lnk) -or (-not (Test-Path -LiteralPath $lnk))) { continue }
            try {
                $sc = $ws.CreateShortcut($lnk)
                $tp = [string]$sc.TargetPath
                $ar = [string]$sc.Arguments
                $ours = ($tp -like "*UnityMeshVPN*") -or ($ar -like "*update-from-github.ps1*")
                if ($ours -and ($sc.IconLocation -ne $desiredLoc)) {
                    $sc.IconLocation = $desiredLoc
                    $sc.Save()
                    $changedLnk = $true
                }
            } catch {}
        }
        if ($changedLnk) {
            if (-not ("UnityMeshShellNotify" -as [type])) {
                Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class UnityMeshShellNotify { [DllImport("shell32.dll")] public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2); }' -ErrorAction SilentlyContinue
            }
            if ("UnityMeshShellNotify" -as [type]) {
                [UnityMeshShellNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
            }
        }
    } catch {}
}

    $hotFiles = @("payload/UnityMeshVPN.exe", "payload/update-from-github.ps1", "payload/version.txt", "payload/app.ico")
    $needsAdmin = $false
    foreach ($c in $changed) {
        if ($hotFiles -notcontains $c.Path) {
            $needsAdmin = $true
            break
        }
    }

    $kb = [Math]::Max(1, [int][Math]::Ceiling($totalBytes / 1024.0))
    Write-UpdProgress 38 ("Загрузка " + $changed.Count + " файл(ов), ~" + $kb + " КБ...")
    Write-Host ""
    Write-Host ("[1/2] Инкрементальное обновление: " + $changed.Count + " файл(ов), ~" + $kb + " КБ...") -ForegroundColor Cyan

    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    $stageDir = Join-Path $workDir "delta"
    $stagePayload = Join-Path $stageDir "payload"
    New-Item -ItemType Directory -Force -Path $stagePayload | Out-Null

    $dlQueue = New-Object System.Collections.Generic.List[object]
    foreach ($c in $changed) {
        $dlQueue.Add(@{
            Path     = $c.Path
            Sha      = $c.Sha
            Size     = $c.Size
            DestPath = (Join-Path $stagePayload $c.Rel)
        })
    }

    $adminScripts = New-Object System.Collections.Generic.List[object]
    foreach ($name in @("install-laptop-admin.ps1", "install-laptop-user.ps1")) {
        $m = $tree | Where-Object { $_.path -eq $name } | Select-Object -First 1
        if ($m) {
            $item = @{
                Path     = [string]$m.path
                Sha      = [string]$m.sha
                Size     = [long]$m.size
                DestPath = (Join-Path $stageDir $name)
            }
            $adminScripts.Add($item)
            if ($needsAdmin) { $dlQueue.Add($item) }
        } elseif ($needsAdmin) {
            return "FALLBACK"
        }
    }

    if (-not (Download-GitBlobsBatch $dlQueue.ToArray() $token "" $totalBytes)) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
        return "FALLBACK"
    }
    Get-ChildItem -LiteralPath $stageDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

    $stoppedGuiForHot = $false
    if (-not $needsAdmin) {
        Write-UpdProgress 92 "Применение обновления и перезапуск..."
        Write-Host "[2/2] Быстрое применение без перезапуска VPN..." -ForegroundColor Cyan
        Start-Sleep -Milliseconds 340
        $guiWasRunning = $false
        if (Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue) {
            $guiWasRunning = $true
            $stoppedGuiForHot = $true
            Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            for ($w = 0; $w -lt 30; $w++) {
                if (-not (Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue)) { break }
                Start-Sleep -Milliseconds 100
            }
        }
        try {
            $orderedChanged = @($changed | Where-Object { $_.Path -ne "payload/version.txt" }) + @($changed | Where-Object { $_.Path -eq "payload/version.txt" })
            foreach ($c in $orderedChanged) {
                $src = Join-Path $stagePayload $c.Rel
                $dst = Join-Path $baseDir $c.Rel
                $dstDir = Split-Path -Parent $dst
                if ($dstDir -and (-not (Test-Path -LiteralPath $dstDir))) {
                    New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
                }
                for ($cpTry = 1; $cpTry -le 3; $cpTry++) {
                    try {
                        Copy-Item -LiteralPath $src -Destination $dst -Force -ErrorAction Stop
                        break
                    } catch {
                        if ($cpTry -ge 3) { throw }
                        Start-Sleep -Milliseconds 300
                    }
                }
                Unblock-File -LiteralPath $dst -ErrorAction SilentlyContinue
            }
            Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
            Sync-VersionedAppIconShortcuts $baseDir
            $exePath = Join-Path $baseDir "UnityMeshVPN.exe"
            if (Test-Path -LiteralPath $exePath) {
                try {
                    Start-Process -FilePath $exePath -WorkingDirectory $baseDir | Out-Null
                } catch {
                    try { Start-Process explorer.exe -ArgumentList $exePath | Out-Null } catch {}
                }
            }
            $installedVer = Get-LocalVersion
            try {
                Write-UpdProgress 100 ("Обновлено до v" + $installedVer)
                Write-UpdDone $installedVer
                Write-Host ""
                Write-Host "==================================================" -ForegroundColor Green
                Write-Host "  ГОТОВО! Быстро обновлено до v$installedVer (без разрыва VPN)." -ForegroundColor Green
                Write-Host "==================================================" -ForegroundColor Green
            } catch {}
            return "DONE"
        } catch {
            try { Write-Host ("Не удалось применить без UAC (" + $_.Exception.Message + "), запрашиваю права администратора...") -ForegroundColor Yellow } catch {}
            $exePathFb = Join-Path $baseDir "UnityMeshVPN.exe"
            if ($adminScripts.Count -lt 2) {
                if ($guiWasRunning -and (Test-Path -LiteralPath $exePathFb)) {
                    try { Start-Process -FilePath $exePathFb -WorkingDirectory $baseDir | Out-Null } catch {
                        try { Start-Process explorer.exe -ArgumentList $exePathFb | Out-Null } catch {}
                    }
                }
                return "FALLBACK"
            }
            if (-not (Download-GitBlobsBatch $adminScripts.ToArray() $token)) {
                if ($guiWasRunning -and (Test-Path -LiteralPath $exePathFb)) {
                    try { Start-Process -FilePath $exePathFb -WorkingDirectory $baseDir | Out-Null } catch {
                        try { Start-Process explorer.exe -ArgumentList $exePathFb | Out-Null } catch {}
                    }
                }
                return "FALLBACK"
            }
            $needsAdmin = $true
        }
    }

    if ($needsAdmin) {
        Write-UpdProgress 70 "Подтвердите окно UAC для обновления службы..."
        Write-Host "[2/2] Применение изменений службы (подтвердите UAC)..." -ForegroundColor Cyan
        $admScript = Join-Path $stageDir "install-laptop-admin.ps1"
        $uacExit = 1
        try {
            $admArgs = if ($Silent) { '-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "' + $admScript + '"' } else { '-NoProfile -ExecutionPolicy Bypass -File "' + $admScript + '"' }
            $spArgs = @{ FilePath = "powershell.exe"; Verb = "RunAs"; PassThru = $true; ArgumentList = $admArgs }
            if ($Silent) { $spArgs["WindowStyle"] = "Hidden" }
            $p = Start-Process @spArgs
            if ($p) {
                try {
                    $p.WaitForExit()
                    $uacExit = $p.ExitCode
                } finally {
                    try { $p.Dispose() } catch {}
                }
            }
        } catch {
            Write-Host "[ОШИБКА] Не удалось запросить права администратора: $_" -ForegroundColor Red
            $uacExit = 1
        }
        if ($uacExit -ne 0) {
            if ($uacExit -eq 2 -and (Test-Path -LiteralPath (Join-Path $baseDir "UnityMeshVPN.exe"))) {
                Write-Host "[ПРЕДУПРЕЖДЕНИЕ] Служба обновлена, но VPN ещё завершает подключение. Продолжаю настройку ярлыков..." -ForegroundColor Yellow
            } else {
                if ($stoppedGuiForHot -and (-not (Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue))) {
                    $exePathRelaunch = Join-Path $baseDir "UnityMeshVPN.exe"
                    if (Test-Path -LiteralPath $exePathRelaunch) {
                        try { Start-Process -FilePath $exePathRelaunch -WorkingDirectory $baseDir | Out-Null } catch {
                            try { Start-Process explorer.exe -ArgumentList $exePathRelaunch | Out-Null } catch {}
                        }
                    }
                }
                Write-UpdError ("Установка службы не завершилась (код " + $uacExit + ")")
                Write-Host "[ОШИБКА] Установка службы не завершилась (код $uacExit)." -ForegroundColor Red
                Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
                return "ERROR"
            }
        }
        Write-UpdProgress 90 "Обновление ярлыков и запуск..."
        $userScript = Join-Path $stageDir "install-laptop-user.ps1"
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $userScript -IsUpdate
        $userExit = $LASTEXITCODE
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
        if ($userExit -ne 0) {
            Write-UpdError "Не удалось обновить ярлыки или запустить окно"
            Write-Host "[ОШИБКА] Служба обновлена, но не удалось обновить ярлыки или запустить окно." -ForegroundColor Red
            return "ERROR"
        }
        $installedVer = Get-LocalVersion
        try {
            Write-UpdProgress 100 ("Обновлено до v" + $installedVer)
            Write-UpdDone $installedVer
            Write-Host ""
            Write-Host "==================================================" -ForegroundColor Green
            Write-Host "  ГОТОВО! Быстро обновлено до версии v$installedVer." -ForegroundColor Green
            Write-Host "==================================================" -ForegroundColor Green
        } catch {}
        return "DONE"
    }
    return "FALLBACK"
}

function Wait-BeforeExit([switch]$RequireKey) {
    if ($NoPause -or $Silent) { return }
    if ($RequireKey) {
        Write-Host ""
        Write-Host "Нажмите Enter для закрытия..." -ForegroundColor DarkGray
        try { [void](Read-Host) } catch { Start-Sleep -Seconds 4 }
    } else {
        Start-Sleep -Seconds 3
    }
}

$localVer = Get-LocalVersion
$token = Get-SavedGitHubToken

if ([string]::IsNullOrWhiteSpace($token)) {
    if ($CheckOnly) {
        Write-Output "NO_TOKEN|$localVer|"
        exit 2
    }
    Write-UpdError "Токен GitHub не найден"
    Write-Host "[ОШИБКА] Токен GitHub не найден в %LOCALAPPDATA%\UnityMeshVPN-Updater\Update-UnityMeshVPN.bat." -ForegroundColor Red
    Write-Host "Запустите UnityMeshVPN-OnlineInstall.bat один раз для настройки обновлений." -ForegroundColor Yellow
    Wait-BeforeExit -RequireKey
    exit 2
}

if ($CheckOnly -or (-not $Force)) {
    if (-not $CheckOnly) {
        Write-UpdProgress 10 "Проверка версии на GitHub..."
        Write-Host "Текущая версия: v$localVer" -ForegroundColor Cyan
        Write-Host "Проверка актуальной версии на GitHub ($ghRepo)..." -ForegroundColor Gray
    }
    $remoteVer = Get-RemoteVersion $token
    if ([string]::IsNullOrWhiteSpace($remoteVer)) {
        if ($CheckOnly) {
            Write-Output "ERROR|$localVer|fetch_failed"
            exit 1
        }
        Write-UpdError "Не удалось проверить версию на GitHub"
        Write-Host "[ОШИБКА] Не удалось проверить версию на GitHub. Проверьте интернет или GitHub-токен." -ForegroundColor Red
        Wait-BeforeExit -RequireKey
        exit 1
    }

    $hasUpdate = Compare-AppVersions $localVer $remoteVer
    if ($CheckOnly) {
        if ($hasUpdate) {
            Write-Output "UPDATE_AVAILABLE|$localVer|$remoteVer"
            exit 10
        } else {
            Write-Output "UP_TO_DATE|$localVer|$remoteVer"
            exit 0
        }
    }

    if (-not $hasUpdate) {
        Write-UpdProgress 100 ("Актуальная версия v" + $localVer)
        Write-UpdDone $localVer
        Write-Host ""
        Write-Host "У вас уже установлена актуальная версия UnityMesh VPN (v$localVer)." -ForegroundColor Green
        Write-Host "Обновление не требуется." -ForegroundColor Green
        Wait-BeforeExit
        exit 0
    }

    Write-Host "Найдена новая версия: v$remoteVer (текущая: v$localVer)." -ForegroundColor Green
}

$deltaResult = Invoke-IncrementalUpdate $token
if ($deltaResult -eq "DONE") {
    Wait-BeforeExit
    exit 0
}
if ($deltaResult -eq "ERROR") {
    Wait-BeforeExit -RequireKey
    exit 1
}
if (-not $Full) {
    Write-UpdProgress 35 "Загрузка полного архива с GitHub..."
    Write-Host "Инкрементальная загрузка недоступна, скачиваю полный архив..." -ForegroundColor Yellow
}

$zipFile = Join-Path $workDir "repo.zip"
$srcDir  = Join-Path $workDir "src"
$apiUrl  = "https://api.github.com/repos/$ghRepo/zipball/$ghBranch"

Write-Host ""
Write-Host "[1/4] Скачивание архива с GitHub ($ghRepo)..." -ForegroundColor Cyan
if (Test-Path -LiteralPath $workDir) {
    Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
}
New-Item -ItemType Directory -Force -Path $workDir, $srcDir | Out-Null

$downloaded = $false
$routes = @(Get-CurlProxyOrder)
$authCfgZip = New-CurlAuthConfigFile $token
try {
    for ($i = 0; $i -lt $routes.Count; $i++) {
        $route = $routes[$i]
        if ($i -gt 0) {
            Write-Host ("Не удалось скачать, пробую " + $route.Label + "...") -ForegroundColor Yellow
            if (Test-Path -LiteralPath $zipFile) {
                Remove-Item -LiteralPath $zipFile -Force -ErrorAction SilentlyContinue
            }
        } else {
            Write-Host ("Маршрут загрузки: " + $route.Label) -ForegroundColor DarkGray
        }
        $speedArgs = if ($i -lt ($routes.Count - 1)) {
            @("--speed-limit", "65536", "--speed-time", "15")
        } else {
            @("--speed-limit", "8192", "--speed-time", "25")
        }
        $curlFlags = if ($Silent) { "-fsSL" } else { "-fL" }
        $curlDlArgs = @($curlFlags, "--retry", "2", "--connect-timeout", "15", "--max-time", "180", "-K", $authCfgZip) + $speedArgs + $route.Args + @(
            "-H", "Accept: application/vnd.github+json",
            "-H", "User-Agent: UnityMeshVPN-Updater",
            $apiUrl,
            "-o", $zipFile
        )
        & curl.exe @curlDlArgs
        if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $zipFile)) {
            $downloaded = $true
            break
        }
    }
} finally {
    if (Test-Path -LiteralPath $authCfgZip) { Remove-Item -LiteralPath $authCfgZip -Force -ErrorAction SilentlyContinue }
}

if (-not $downloaded) {
    Write-UpdError "Не удалось скачать архив с GitHub"
    Write-Host "[ОШИБКА] Не удалось скачать архив с GitHub." -ForegroundColor Red
    Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    Wait-BeforeExit -RequireKey
    exit 1
}

Write-UpdProgress 55 "Распаковка архива и проверка файлов..."
Write-Host ""
Write-Host "[2/4] Распаковка и проверка файлов..." -ForegroundColor Cyan
$stageDir = ""
try {
    $extractedFast = $false
    $tarExe = Get-Command tar.exe -ErrorAction SilentlyContinue
    if ($tarExe) {
        try {
            & tar.exe -xf $zipFile -C $srcDir 2>$null
            if ($LASTEXITCODE -eq 0) { $extractedFast = $true }
        } catch {}
    }
    if (-not $extractedFast) {
        try {
            if (Test-Path -LiteralPath $srcDir) { Remove-Item -LiteralPath $srcDir -Recurse -Force -ErrorAction SilentlyContinue }
            New-Item -ItemType Directory -Force -Path $srcDir | Out-Null
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [System.IO.Compression.ZipFile]::ExtractToDirectory($zipFile, $srcDir)
            $extractedFast = $true
        } catch {}
    }
    if (-not $extractedFast) { throw "Не удалось распаковать архив" }
    $adm = Get-ChildItem -LiteralPath $srcDir -Filter "install-laptop-admin.ps1" -Recurse -File | Select-Object -First 1
    if (-not $adm) { throw "Не найден install-laptop-admin.ps1" }
    $stageDir = $adm.DirectoryName
    if (-not (Test-Path -LiteralPath (Join-Path $stageDir "payload\UnityMeshVPN.exe"))) {
        throw "Не найден payload\UnityMeshVPN.exe"
    }
    Get-ChildItem -LiteralPath $stageDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
} catch {
    Write-UpdError "Ошибка распаковки архива обновления"
    Write-Host "[ОШИБКА] Ошибка распаковки: $_" -ForegroundColor Red
    Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    Wait-BeforeExit -RequireKey
    exit 1
}

Write-UpdProgress 70 "Подтвердите окно UAC для обновления службы..."
Write-Host ""
Write-Host "[3/4] Установка службы (подтвердите окно UAC)..." -ForegroundColor Cyan
$admScript = Join-Path $stageDir "install-laptop-admin.ps1"
$uacExit = 1
try {
    $admArgs = if ($Silent) { '-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "' + $admScript + '"' } else { '-NoProfile -ExecutionPolicy Bypass -File "' + $admScript + '"' }
    $spArgs = @{ FilePath = "powershell.exe"; Verb = "RunAs"; PassThru = $true; ArgumentList = $admArgs }
    if ($Silent) { $spArgs["WindowStyle"] = "Hidden" }
    $p = Start-Process @spArgs
    if ($p) {
        try {
            $p.WaitForExit()
            $uacExit = $p.ExitCode
        } finally {
            try { $p.Dispose() } catch {}
        }
    }
} catch {
    Write-Host "[ОШИБКА] Не удалось запросить права администратора: $_" -ForegroundColor Red
    $uacExit = 1
}
if ($uacExit -ne 0) {
    if ($uacExit -eq 2 -and (Test-Path -LiteralPath (Join-Path $baseDir "UnityMeshVPN.exe"))) {
        Write-Host "[ПРЕДУПРЕЖДЕНИЕ] Служба обновлена, но VPN ещё завершает подключение. Продолжаю настройку ярлыков..." -ForegroundColor Yellow
    } else {
        Write-UpdError ("Установка службы не завершилась (код " + $uacExit + ")")
        Write-Host "[ОШИБКА] Установка службы не завершилась (код $uacExit)." -ForegroundColor Red
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
        Wait-BeforeExit -RequireKey
        exit 1
    }
}

Write-UpdProgress 90 "Обновление ярлыков и запуск UnityMesh VPN..."
Write-Host ""
Write-Host "[4/4] Обновление ярлыков и запуск UnityMesh VPN..." -ForegroundColor Cyan
$userScript = Join-Path $stageDir "install-laptop-user.ps1"
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $userScript -IsUpdate
$userExit = $LASTEXITCODE

Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue

if ($userExit -ne 0) {
    Write-UpdError "Не удалось обновить ярлыки или запустить окно"
    Write-Host "[ОШИБКА] Служба обновлена, но не удалось обновить ярлыки или запустить окно." -ForegroundColor Red
    Wait-BeforeExit -RequireKey
    exit 1
}

$installedVer = Get-LocalVersion
try {
    Write-UpdProgress 100 ("Обновлено до v" + $installedVer)
    Write-UpdDone $installedVer
    Write-Host ""
    Write-Host "==================================================" -ForegroundColor Green
    Write-Host "  ГОТОВО! Обновлено до версии v$installedVer." -ForegroundColor Green
    Write-Host "==================================================" -ForegroundColor Green
} catch {}
if (-not $NoPause) { Start-Sleep -Seconds 4 }
exit 0
