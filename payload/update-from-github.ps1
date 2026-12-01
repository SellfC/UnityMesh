param(
    [switch]$CheckOnly,
    [switch]$Force,
    [switch]$NoPause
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

function Get-RemoteVersion([string]$token) {
    if ([string]::IsNullOrWhiteSpace($token)) { return "" }
    $url = "https://api.github.com/repos/$ghRepo/contents/payload/version.txt?ref=$ghBranch"
    foreach ($route in @(Get-CurlProxyOrder)) {
        try {
            $curlArgs = @("-fsSL", "--retry", "1", "--connect-timeout", "10", "--max-time", "15") + $route.Args + @(
                "-H", "Accept: application/vnd.github.raw+json",
                "-H", ("Authorization: Bearer " + $token),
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
    return ""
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
    $curlDlArgs = @("-fL", "--retry", "2", "--connect-timeout", "15") + $speedArgs + $route.Args + @(
        "-H", "Accept: application/vnd.github+json",
        "-H", ("Authorization: Bearer " + $token),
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
