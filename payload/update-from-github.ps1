param(
    [switch]$CheckOnly,
    [switch]$Force,
    [switch]$NoPause,
    [switch]$Full
)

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
$workDir      = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Setup"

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
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $iar = $tcp.BeginConnect($hostIp, $port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne($timeoutMs, $false)) {
            $tcp.EndConnect($iar)
            return $true
        }
    } catch {}
    finally {
        if ($tcp) {
            try { $tcp.Close() } catch {}
        }
    }
    return $false
}

function Get-CurlProxyOrder {
    if (Test-LocalProxyListening "127.0.0.1" 10813 150) {
        return @(
            @{ Args = @("-x", "http://127.0.0.1:10813"); Label = "через VPN-прокси 127.0.0.1:10813"; IsProxy = $true },
            @{ Args = @(); Label = "напрямую"; IsProxy = $false }
        )
    }
    return @(
        @{ Args = @(); Label = "напрямую"; IsProxy = $false }
    )
}

function New-CurlAuthConfigFile([string]$token) {
    New-Item -ItemType Directory -Force -Path $workDir | Out-Null
    $cfgPath = Join-Path $workDir ("curl_auth_" + [Guid]::NewGuid().ToString("N") + ".cfg")
    $safeTok = ($token -replace '[\r\n"]', '')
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
    try {
        if (-not (Test-Path -LiteralPath $filePath -PathType Leaf)) { return "" }
        $bytes = [System.IO.File]::ReadAllBytes($filePath)
        $hdr = [System.Text.Encoding]::ASCII.GetBytes("blob " + $bytes.Length + "`0")
        $buf = New-Object byte[] ($hdr.Length + $bytes.Length)
        [System.Buffer]::BlockCopy($hdr, 0, $buf, 0, $hdr.Length)
        [System.Buffer]::BlockCopy($bytes, 0, $buf, $hdr.Length, $bytes.Length)
        $sha1 = [System.Security.Cryptography.SHA1]::Create()
        $hash = $sha1.ComputeHash($buf)
        return (($hash | ForEach-Object { $_.ToString("x2") }) -join "")
    } catch {
        return ""
    } finally {
        if ($sha1) {
            try { $sha1.Dispose() } catch {}
        }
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

function Download-GitBlobsBatch([array]$items, [string]$token) {
    if (-not $items -or $items.Count -eq 0) { return $true }
    if ($items.Count -gt 20) { return $false }

    foreach ($it in $items) {
        $parent = Split-Path -Parent $it.DestPath
        if ($parent -and (-not (Test-Path -LiteralPath $parent))) {
            New-Item -ItemType Directory -Force -Path $parent | Out-Null
        }
    }

    $routes = @(Get-CurlProxyOrder)
    $authCfg = New-CurlAuthConfigFile $token
    try {
        for ($i = 0; $i -lt $routes.Count; $i++) {
            $route = $routes[$i]
            $speedArgs = @()
            if ($i -lt ($routes.Count - 1)) {
                $speedArgs = @("--speed-limit", "65536", "--speed-time", "15")
            }
            $targetArgs = New-Object System.Collections.Generic.List[string]
            foreach ($it in $items) {
                $targetArgs.Add("-o")
                $targetArgs.Add($it.DestPath)
                $targetArgs.Add("https://api.github.com/repos/$ghRepo/git/blobs/" + $it.Sha)
            }
            $curlDlArgs = @("-fsSL", "--retry", "1", "--connect-timeout", "15", "-K", $authCfg) + $speedArgs + $route.Args + @(
                "-H", "Accept: application/vnd.github.raw+json",
                "-H", "User-Agent: UnityMeshVPN-Updater"
            ) + @($targetArgs)

            & curl.exe @curlDlArgs 2>$null
            $allOk = ($LASTEXITCODE -eq 0)
            if ($allOk) {
                foreach ($it in $items) {
                    $dlSha = Get-GitBlobSha $it.DestPath
                    if ($dlSha -ne $it.Sha) {
                        $allOk = $false
                        break
                    }
                }
            }
            if ($allOk) { return $true }

            foreach ($it in $items) {
                if (Test-Path -LiteralPath $it.DestPath) {
                    Remove-Item -LiteralPath $it.DestPath -Force -ErrorAction SilentlyContinue
                }
            }
        }
    } finally {
        if (Test-Path -LiteralPath $authCfg) { Remove-Item -LiteralPath $authCfg -Force -ErrorAction SilentlyContinue }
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

    $tree = Get-GitHubRepoTree $token
    if (-not $tree -or $tree.Count -eq 0) { return "FALLBACK" }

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
    if ($changed.Count -gt 20) {
        return "FALLBACK"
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

    if (-not (Download-GitBlobsBatch $dlQueue.ToArray() $token)) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
        return "FALLBACK"
    }
    Get-ChildItem -LiteralPath $stageDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

    if (-not $needsAdmin) {
        Write-Host "[2/2] Быстрое применение без перезапуска VPN..." -ForegroundColor Cyan
        $guiWasRunning = $false
        if (Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue) {
            $guiWasRunning = $true
            Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            for ($w = 0; $w -lt 15; $w++) {
                if (-not (Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue)) { break }
                Start-Sleep -Milliseconds 100
            }
        }
        try {
            foreach ($c in $changed) {
                $src = Join-Path $stagePayload $c.Rel
                $dst = Join-Path $baseDir $c.Rel
                $dstDir = Split-Path -Parent $dst
                if ($dstDir -and (-not (Test-Path -LiteralPath $dstDir))) {
                    New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
                }
                Copy-Item -LiteralPath $src -Destination $dst -Force -ErrorAction Stop
                Unblock-File -LiteralPath $dst -ErrorAction SilentlyContinue
            }
            Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
            $exePath = Join-Path $baseDir "UnityMeshVPN.exe"
            if (Test-Path -LiteralPath $exePath) {
                Start-Process explorer.exe -ArgumentList $exePath
            }
            $installedVer = Get-LocalVersion
            Write-Host ""
            Write-Host "==================================================" -ForegroundColor Green
            Write-Host "  ГОТОВО! Быстро обновлено до v$installedVer (без разрыва VPN)." -ForegroundColor Green
            Write-Host "==================================================" -ForegroundColor Green
            return "DONE"
        } catch {
            Write-Host ("Не удалось применить без UAC (" + $_.Exception.Message + "), запрашиваю права администратора...") -ForegroundColor Yellow
            if ($adminScripts.Count -lt 2) {
                if ($guiWasRunning -and (Test-Path -LiteralPath (Join-Path $baseDir "UnityMeshVPN.exe"))) {
                    try { Start-Process explorer.exe -ArgumentList (Join-Path $baseDir "UnityMeshVPN.exe") } catch {}
                }
                return "FALLBACK"
            }
            if (-not (Download-GitBlobsBatch $adminScripts.ToArray() $token)) {
                return "FALLBACK"
            }
            $needsAdmin = $true
        }
    }

    if ($needsAdmin) {
        Write-Host "[2/2] Применение изменений службы (подтвердите UAC)..." -ForegroundColor Cyan
        $admScript = Join-Path $stageDir "install-laptop-admin.ps1"
        $uacExit = 1
        try {
            $p = Start-Process -FilePath "powershell.exe" -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File "' + $admScript + '"')
            $uacExit = $p.ExitCode
        } catch {
            Write-Host "[ОШИБКА] Не удалось запросить права администратора: $_" -ForegroundColor Red
            $uacExit = 1
        }
        if ($uacExit -ne 0) {
            Write-Host "[ОШИБКА] Установка службы не завершилась (код $uacExit)." -ForegroundColor Red
            Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
            return "ERROR"
        }
        $userScript = Join-Path $stageDir "install-laptop-user.ps1"
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $userScript
        $userExit = $LASTEXITCODE
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
        if ($userExit -ne 0) {
            Write-Host "[ОШИБКА] Служба обновлена, но не удалось обновить ярлыки или запустить окно." -ForegroundColor Red
            return "ERROR"
        }
        $installedVer = Get-LocalVersion
        Write-Host ""
        Write-Host "==================================================" -ForegroundColor Green
        Write-Host "  ГОТОВО! Быстро обновлено до версии v$installedVer." -ForegroundColor Green
        Write-Host "==================================================" -ForegroundColor Green
        return "DONE"
    }
    return "FALLBACK"
}

function Wait-BeforeExit([switch]$RequireKey) {
    if ($NoPause) { return }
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
    Write-Host "[ОШИБКА] Токен GitHub не найден в %LOCALAPPDATA%\UnityMeshVPN-Updater\Update-UnityMeshVPN.bat." -ForegroundColor Red
    Write-Host "Запустите UnityMeshVPN-OnlineInstall.bat один раз для настройки обновлений." -ForegroundColor Yellow
    Wait-BeforeExit -RequireKey
    exit 2
}

if ($CheckOnly -or (-not $Force)) {
    if (-not $CheckOnly) {
        Write-Host "Текущая версия: v$localVer" -ForegroundColor Cyan
        Write-Host "Проверка актуальной версии на GitHub ($ghRepo)..." -ForegroundColor Gray
    }
    $remoteVer = Get-RemoteVersion $token
    if ([string]::IsNullOrWhiteSpace($remoteVer)) {
        if ($CheckOnly) {
            Write-Output "ERROR|$localVer|fetch_failed"
            exit 1
        }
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
        $speedArgs = @()
        if ($i -lt ($routes.Count - 1)) {
            $speedArgs = @("--speed-limit", "65536", "--speed-time", "15")
        }
        $curlDlArgs = @("-fL", "--retry", "2", "--connect-timeout", "15", "-K", $authCfgZip) + $speedArgs + $route.Args + @(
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
    Write-Host "[ОШИБКА] Не удалось скачать архив с GitHub." -ForegroundColor Red
    Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    Wait-BeforeExit -RequireKey
    exit 1
}

Write-Host ""
Write-Host "[2/4] Распаковка и проверка файлов..." -ForegroundColor Cyan
$stageDir = ""
try {
    Expand-Archive -LiteralPath $zipFile -DestinationPath $srcDir -Force
    $adm = Get-ChildItem -LiteralPath $srcDir -Filter "install-laptop-admin.ps1" -Recurse -File | Select-Object -First 1
    if (-not $adm) { throw "Не найден install-laptop-admin.ps1" }
    $stageDir = $adm.DirectoryName
    if (-not (Test-Path -LiteralPath (Join-Path $stageDir "payload\UnityMeshVPN.exe"))) {
        throw "Не найден payload\UnityMeshVPN.exe"
    }
    Get-ChildItem -LiteralPath $stageDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
} catch {
    Write-Host "[ОШИБКА] Ошибка распаковки: $_" -ForegroundColor Red
    Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    Wait-BeforeExit -RequireKey
    exit 1
}

Write-Host ""
Write-Host "[3/4] Установка службы (подтвердите окно UAC)..." -ForegroundColor Cyan
$admScript = Join-Path $stageDir "install-laptop-admin.ps1"
$uacExit = 1
try {
    $p = Start-Process -FilePath "powershell.exe" -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File "' + $admScript + '"')
    $uacExit = $p.ExitCode
} catch {
    Write-Host "[ОШИБКА] Не удалось запросить права администратора: $_" -ForegroundColor Red
    $uacExit = 1
}
if ($uacExit -ne 0) {
    Write-Host "[ОШИБКА] Установка службы не завершилась (код $uacExit)." -ForegroundColor Red
    Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    Wait-BeforeExit -RequireKey
    exit 1
}

Write-Host ""
Write-Host "[4/4] Обновление ярлыков и запуск UnityMesh VPN..." -ForegroundColor Cyan
$userScript = Join-Path $stageDir "install-laptop-user.ps1"
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $userScript
$userExit = $LASTEXITCODE

Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue

if ($userExit -ne 0) {
    Write-Host "[ОШИБКА] Служба обновлена, но не удалось обновить ярлыки или запустить окно." -ForegroundColor Red
    Wait-BeforeExit -RequireKey
    exit 1
}

$installedVer = Get-LocalVersion
Write-Host ""
Write-Host "==================================================" -ForegroundColor Green
Write-Host "  ГОТОВО! Обновлено до версии v$installedVer." -ForegroundColor Green
Write-Host "==================================================" -ForegroundColor Green
if (-not $NoPause) { Start-Sleep -Seconds 4 }
exit 0
