@echo off
setlocal
set "GH_REPO=SellfC/UnityMesh"
set "GH_BRANCH=main"
set "GH_TOKEN=PASTE_YOUR_READONLY_GITHUB_TOKEN_HERE"
set "SELF_BAT=%~f0"
set "UM_ARG1=%~1"
set "UM_ARG2=%~2"
set "UM_ARG3=%~3"
set "UM_ARG4=%~4"
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$s=[IO.File]::ReadAllText($env:SELF_BAT,[Text.Encoding]::UTF8);$m='#__UM_'+'PS_BEGIN__';$i=$s.IndexOf($m);if($i -lt 0){exit 99};& ([ScriptBlock]::Create($s.Substring($i+$m.Length)))"
exit /b %ERRORLEVEL%
#__UM_PS_BEGIN__
$ErrorActionPreference = 'Continue'
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $OutputEncoding = [System.Text.Encoding]::UTF8
    $Host.UI.RawUI.WindowTitle = "Установка / Обновление UnityMesh VPN"
} catch {}

try {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class UmConsoleHelper {
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern IntPtr GetStdHandle(int nStdHandle);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetConsoleMode(IntPtr hConsoleHandle, out uint lpMode);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool SetConsoleMode(IntPtr hConsoleHandle, uint dwMode);
    public static void DisableQuickEdit() {
        IntPtr h = GetStdHandle(-10);
        uint mode;
        if (GetConsoleMode(h, out mode)) {
            mode &= ~0x0040u;
            mode |= 0x0080u;
            SetConsoleMode(h, mode);
        }
    }
}
"@ -ErrorAction SilentlyContinue
    [UmConsoleHelper]::DisableQuickEdit()
} catch {}

$rawArgs = @($env:UM_ARG1, $env:UM_ARG2, $env:UM_ARG3, $env:UM_ARG4) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
$NoPause      = $false
$ForceUpdate  = $false
$DryRun       = $false
$NoLocalReuse = $false
foreach ($a in $rawArgs) {
    switch ($a.Trim().ToLowerInvariant()) {
        "--no-pause"       { $NoPause = $true }
        "--force"          { $ForceUpdate = $true }
        "--dry-run"        { $DryRun = $true }
        "--no-local-reuse" { $NoLocalReuse = $true }
    }
}

$ghRepo     = if ([string]::IsNullOrWhiteSpace($env:GH_REPO)) { "SellfC/UnityMesh" } else { $env:GH_REPO.Trim() }
$ghBranch   = if ([string]::IsNullOrWhiteSpace($env:GH_BRANCH)) { "main" } else { $env:GH_BRANCH.Trim() }
$ghToken    = if ($null -eq $env:GH_TOKEN) { "" } else { $env:GH_TOKEN.Trim() }
$selfBat    = if ($null -eq $env:SELF_BAT) { "" } else { $env:SELF_BAT.Trim() }

$baseDir      = "C:\Users\Public\Documents\UnityMeshVPN"
$workDir      = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Setup"
$cacheDir     = Join-Path $workDir "cache"
$stageDir     = if ($DryRun) { Join-Path $workDir "dry_stage" } else { Join-Path $workDir "stage" }
$dlDir        = Join-Path $workDir "dl"
$updaterDir   = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater"
$updaterBat   = Join-Path $updaterDir "Update-UnityMeshVPN.bat"
$localVerFile = Join-Path $baseDir "version.txt"

function Remove-DirFast([string]$path) {
    if ([string]::IsNullOrWhiteSpace($path)) { return }
    try {
        if ([System.IO.Directory]::Exists($path)) {
            [System.IO.Directory]::Delete($path, $true)
        }
    } catch {
        try { cmd.exe /c ('rmdir /s /q "' + $path + '"') > $null 2>&1 } catch {}
    }
}

function Pause-IfNeeded([switch]$IsError, [int]$Seconds = 5) {
    if ($NoPause) { return }
    if ($IsError) {
        Write-Host ""
        Write-Host "Нажмите Enter для закрытия..." -ForegroundColor DarkGray
        try { [void](Read-Host) } catch { Start-Sleep -Seconds $Seconds }
    } else {
        Start-Sleep -Seconds $Seconds
    }
}

Write-Host "==================================================" -ForegroundColor Cyan
Write-Host "  UnityMesh VPN — Быстрая установка и обновление" -ForegroundColor Cyan
Write-Host "==================================================" -ForegroundColor Cyan
Write-Host ""

$tokPlaceholder = "PASTE_YOUR_READONLY_" + "GITHUB_TOKEN_HERE"
if ([string]::IsNullOrWhiteSpace($ghToken) -or $ghToken -eq $tokPlaceholder) {
    $batName = if ($selfBat) { Split-Path -Leaf $selfBat } else { "UnityMeshVPN-OnlineInstall.bat" }
    Write-Host "[ОШИБКА] Не указан GitHub токен (GH_TOKEN) в начале этого .bat-файла!" -ForegroundColor Red
    Write-Host "Откройте $batName в Блокноте и вставьте Fine-Grained Read-Only токен для $ghRepo в строку:"
    Write-Host '  set "GH_TOKEN=..."'
    Pause-IfNeeded -IsError
    exit 2
}

$safeToken = ($ghToken -replace '[\r\n"]', '')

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
        if ($tcp) { try { $tcp.Close() } catch {} }
    }
    return $false
}

function Get-GitBlobSha([string]$filePath) {
    $sha1 = $null
    $fs = $null
    try {
        if (-not [System.IO.File]::Exists($filePath)) { return "" }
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

function Get-DownloadRoutes {
    $routes = @(
        @{ Name = "direct4"; Label = "напрямую (IPv4)"; Extra = @("-4"); Proxy = "" },
        @{ Name = "direct";  Label = "напрямую";         Extra = @();     Proxy = "" }
    )
    if (Test-LocalProxyListening "127.0.0.1" 10813 150) {
        $routes += @{ Name = "proxy"; Label = "через VPN-прокси 127.0.0.1:10813"; Extra = @(); Proxy = "http://127.0.0.1:10813" }
    }
    return $routes
}

function Invoke-CurlFileWithWorkingDir([string]$workingDir, [string[]]$configLines, [string[]]$cliArgs, [int]$timeoutMs = 30000) {
    $cfgName = "req_" + [Guid]::NewGuid().ToString("N").Substring(0, 8) + ".cfg"
    $cfgPath = Join-Path $workingDir $cfgName
    $p = $null
    try {
        [System.IO.File]::WriteAllLines($cfgPath, $configLines, [System.Text.Encoding]::ASCII)
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = "curl.exe"
        $allArgs = @($cliArgs) + @("-K", $cfgName)
        $psi.Arguments = ($allArgs -join " ")
        $psi.WorkingDirectory = $workingDir
        $psi.UseShellExecute = $false
        $psi.RedirectStandardError = $true
        $psi.CreateNoWindow = $true
        $p = [System.Diagnostics.Process]::Start($psi)
        if ($null -eq $p) { return @{ ExitCode = 1; Error = "start_failed" } }
        $errTask = $p.StandardError.ReadToEndAsync()
        if (-not $p.WaitForExit($timeoutMs)) {
            try { $p.Kill() } catch {}
            try { $null = $errTask.Wait(1000) } catch {}
            return @{ ExitCode = 124; Error = "timeout" }
        }
        $err = ""
        try { $err = $errTask.GetAwaiter().GetResult() } catch {}
        return @{ ExitCode = $p.ExitCode; Error = $err }
    } catch {
        return @{ ExitCode = 1; Error = $_.Exception.Message }
    } finally {
        if ($null -ne $p) { try { $p.Dispose() } catch {} }
        try { if ([System.IO.File]::Exists($cfgPath)) { [System.IO.File]::Delete($cfgPath) } } catch {}
    }
}

function Normalize-Ver([string]$raw) {
    if ([string]::IsNullOrWhiteSpace($raw)) { return "" }
    $v = $raw.Trim().TrimStart('v', 'V')
    if ($v -match '^\d+\.\d+$') { $v = "$v.0" }
    return $v
}

$swTotal = [System.Diagnostics.Stopwatch]::StartNew()
New-Item -ItemType Directory -Force -Path $workDir, $cacheDir | Out-Null
Remove-DirFast $stageDir
Remove-DirFast $dlDir
Remove-DirFast (Join-Path $workDir "src")
try {
    $oldZip = Join-Path $workDir "repo.zip"
    if ([System.IO.File]::Exists($oldZip)) { [System.IO.File]::Delete($oldZip) }
} catch {}
New-Item -ItemType Directory -Force -Path $stageDir, $dlDir | Out-Null

# [1/5] GitHub tree + fast version check
Write-Host ("[1/5] Проверка версии и списка файлов ({0})..." -f $ghRepo) -ForegroundColor Cyan

$routes = @(Get-DownloadRoutes)
$preferredRouteIdx = 0
$rawRef = $ghBranch
$commitUrl = "https://api.github.com/repos/$ghRepo/commits/$ghBranch"
for ($ri = 0; $ri -lt $routes.Count; $ri++) {
    $r = $routes[$ri]
    $shaPath = Join-Path $workDir "commit.sha"
    try { if ([System.IO.File]::Exists($shaPath)) { [System.IO.File]::Delete($shaPath) } } catch {}
    $cfgLines = New-Object System.Collections.Generic.List[string]
    $cfgLines.Add('silent')
    $cfgLines.Add('fail')
    $cfgLines.Add('location')
    $cfgLines.Add('connect-timeout = 8')
    $cfgLines.Add('max-time = 12')
    $cfgLines.Add(('header = "Authorization: Bearer ' + $safeToken + '"'))
    $cfgLines.Add('header = "Accept: application/vnd.github.sha"')
    $cfgLines.Add('header = "User-Agent: UnityMeshVPN-Installer"')
    $cfgLines.Add('header = "Cache-Control: no-cache"')
    if (-not [string]::IsNullOrWhiteSpace([string]$r.Proxy)) { $cfgLines.Add(('proxy = "' + $r.Proxy + '"')) }
    $cfgLines.Add(('url = "' + $commitUrl + '"'))
    $cfgLines.Add('output = "commit.sha"')
    $resC = Invoke-CurlFileWithWorkingDir $workDir $cfgLines.ToArray() $r.Extra 15000
    if ($resC.ExitCode -eq 0 -and [System.IO.File]::Exists($shaPath)) {
        $shaCand = ([System.IO.File]::ReadAllText($shaPath, [System.Text.Encoding]::UTF8)).Trim()
        if ($shaCand -match '^[0-9a-fA-F]{40}$') {
            $rawRef = $shaCand
            $preferredRouteIdx = $ri
            break
        }
    }
}
try {
    $cp = Join-Path $workDir "commit.sha"
    if ([System.IO.File]::Exists($cp)) { [System.IO.File]::Delete($cp) }
} catch {}

$commitRoutes = New-Object System.Collections.Generic.List[object]
$commitRoutes.Add($routes[$preferredRouteIdx])
for ($ri = 0; $ri -lt $routes.Count; $ri++) {
    if ($ri -ne $preferredRouteIdx) { $commitRoutes.Add($routes[$ri]) }
}

$treeBlobs = $null
$treeUrl = "https://api.github.com/repos/$ghRepo/git/trees/${rawRef}?recursive=1"

for ($ri = 0; $ri -lt $commitRoutes.Count; $ri++) {
    $r = $commitRoutes[$ri]
    $outName = "tree.json"
    $outPath = Join-Path $workDir $outName
    try { if ([System.IO.File]::Exists($outPath)) { [System.IO.File]::Delete($outPath) } } catch {}
    $cfgLines = New-Object System.Collections.Generic.List[string]
    $cfgLines.Add('silent')
    $cfgLines.Add('show-error')
    $cfgLines.Add('fail')
    $cfgLines.Add('location')
    $cfgLines.Add('connect-timeout = 10')
    $cfgLines.Add('max-time = 20')
    $cfgLines.Add(('header = "Authorization: Bearer ' + $safeToken + '"'))
    $cfgLines.Add('header = "Accept: application/vnd.github+json"')
    $cfgLines.Add('header = "User-Agent: UnityMeshVPN-Installer"')
    $cfgLines.Add('header = "Cache-Control: no-cache"')
    if (-not [string]::IsNullOrWhiteSpace([string]$r.Proxy)) { $cfgLines.Add(('proxy = "' + $r.Proxy + '"')) }
    $cfgLines.Add(('url = "' + $treeUrl + '"'))
    $cfgLines.Add(('output = "' + $outName + '"'))

    $res = Invoke-CurlFileWithWorkingDir $workDir $cfgLines.ToArray() $r.Extra 25000
    if ($res.ExitCode -eq 0 -and [System.IO.File]::Exists($outPath)) {
        try {
            $jsonRaw = [System.IO.File]::ReadAllText($outPath, [System.Text.Encoding]::UTF8)
            $treeObj = $jsonRaw | ConvertFrom-Json
            if ($treeObj -and (-not $treeObj.truncated) -and $treeObj.tree) {
                $treeBlobs = @($treeObj.tree | Where-Object { $_.type -eq "blob" })
                $routes = $commitRoutes.ToArray()
                $preferredRouteIdx = $ri
                break
            }
        } catch {}
    }
}
try {
    $tp = Join-Path $workDir "tree.json"
    if ([System.IO.File]::Exists($tp)) { [System.IO.File]::Delete($tp) }
} catch {}

$orderedRoutes = New-Object System.Collections.Generic.List[object]
$orderedRoutes.Add($routes[$preferredRouteIdx])
for ($ri = 0; $ri -lt $routes.Count; $ri++) {
    if ($ri -ne $preferredRouteIdx) { $orderedRoutes.Add($routes[$ri]) }
}

if ((-not $ForceUpdate) -and (-not $DryRun) -and [System.IO.File]::Exists($localVerFile)) {
    $coreReady = $true
    foreach ($req in @("UnityMeshVPN.exe", "run-vpn.ps1", "bin\xray.exe", "bin\sing-box.exe", "bin\wintun.dll")) {
        if (-not [System.IO.File]::Exists((Join-Path $baseDir $req))) {
            $coreReady = $false
            break
        }
    }
    if ($coreReady) {
        $lvStr = Normalize-Ver ([System.IO.File]::ReadAllText($localVerFile, [System.Text.Encoding]::UTF8))
        $rvStr = ""
        $verUrls = @(
            @{ Url = "https://raw.githubusercontent.com/$ghRepo/$rawRef/payload/version.txt"; Accept = "text/plain" },
            @{ Url = "https://api.github.com/repos/$ghRepo/contents/payload/version.txt?ref=$rawRef"; Accept = "application/vnd.github.raw+json" }
        )
        foreach ($vu in $verUrls) {
            if ($rvStr) { break }
            foreach ($r in $orderedRoutes) {
                $vName = "ver.txt"
                $vPath = Join-Path $workDir $vName
                try { if ([System.IO.File]::Exists($vPath)) { [System.IO.File]::Delete($vPath) } } catch {}
                $cfgLines = New-Object System.Collections.Generic.List[string]
                $cfgLines.Add('silent')
                $cfgLines.Add('fail')
                $cfgLines.Add('location')
                $cfgLines.Add('connect-timeout = 8')
                $cfgLines.Add('max-time = 12')
                $cfgLines.Add(('header = "Authorization: Bearer ' + $safeToken + '"'))
                $cfgLines.Add(('header = "Accept: ' + $vu.Accept + '"'))
                $cfgLines.Add('header = "User-Agent: UnityMeshVPN-Installer"')
                $cfgLines.Add('header = "Cache-Control: no-cache"')
                if (-not [string]::IsNullOrWhiteSpace([string]$r.Proxy)) { $cfgLines.Add(('proxy = "' + $r.Proxy + '"')) }
                $cfgLines.Add(('url = "' + $vu.Url + '"'))
                $cfgLines.Add(('output = "' + $vName + '"'))
                $resV = Invoke-CurlFileWithWorkingDir $workDir $cfgLines.ToArray() $r.Extra 15000
                if ($resV.ExitCode -eq 0 -and [System.IO.File]::Exists($vPath)) {
                    $cand = Normalize-Ver ([System.IO.File]::ReadAllText($vPath, [System.Text.Encoding]::UTF8))
                    if ($cand -match '^\d+\.\d+\.\d+(\.\d+)?$') {
                        $rvStr = $cand
                        break
                    }
                }
            }
        }
        try {
            $vp = Join-Path $workDir "ver.txt"
            if ([System.IO.File]::Exists($vp)) { [System.IO.File]::Delete($vp) }
        } catch {}

        [version]$lv = $null
        [version]$rv = $null
        if ([version]::TryParse($lvStr, [ref]$lv) -and [version]::TryParse($rvStr, [ref]$rv)) {
            if ($lv -ge $rv) {
                try {
                    New-Item -ItemType Directory -Force -Path $updaterDir | Out-Null
                    if ($selfBat -and [System.IO.File]::Exists($selfBat) -and ($selfBat -ine $updaterBat)) {
                        [System.IO.File]::Copy($selfBat, $updaterBat, $true)
                    }
                } catch {}
                Write-Host ("  У вас уже установлена актуальная версия UnityMesh VPN (v{0}). Обновление не требуется." -f $lv) -ForegroundColor Green
                Write-Host "  (Для полной переустановки запустите с параметром --force)" -ForegroundColor DarkGray
                Remove-DirFast $workDir
                Pause-IfNeeded -Seconds 4
                exit 0
            } else {
                Write-Host ("  Найдена новая версия: v{0} (текущая: v{1})." -f $rv, $lv) -ForegroundColor Green
            }
        }
    }
}

$usedFallbackZip = $false
[int]$reusedCount = 0
[long]$reusedBytes = 0
[int]$dlFileCount = 0
[long]$dlFileBytes = 0

function Invoke-ZipballFallback {
    Write-Host "  Переключаюсь на резервную загрузку полного архива..." -ForegroundColor Yellow
    $zipPath = Join-Path $workDir "repo.zip"
    $srcPath = Join-Path $workDir "src"
    Remove-DirFast $srcPath
    New-Item -ItemType Directory -Force -Path $srcPath | Out-Null
    $zipUrl = "https://api.github.com/repos/$ghRepo/zipball/$ghBranch"
    $ok = $false
    foreach ($r in $orderedRoutes) {
        try { if ([System.IO.File]::Exists($zipPath)) { [System.IO.File]::Delete($zipPath) } } catch {}
        Write-Host ("  Маршрут архива: {0}..." -f $r.Label) -ForegroundColor DarkGray
        $cfgLines = New-Object System.Collections.Generic.List[string]
        $cfgLines.Add('fail')
        $cfgLines.Add('location')
        $cfgLines.Add('retry = 1')
        $cfgLines.Add('connect-timeout = 15')
        $cfgLines.Add('max-time = 180')
        $cfgLines.Add('speed-limit = 16384')
        $cfgLines.Add('speed-time = 15')
        $cfgLines.Add(('header = "Authorization: Bearer ' + $safeToken + '"'))
        $cfgLines.Add('header = "Accept: application/vnd.github+json"')
        $cfgLines.Add('header = "User-Agent: UnityMeshVPN-Installer"')
        if (-not [string]::IsNullOrWhiteSpace([string]$r.Proxy)) { $cfgLines.Add(('proxy = "' + $r.Proxy + '"')) }
        $cfgLines.Add(('url = "' + $zipUrl + '"'))
        $cfgLines.Add('output = "repo.zip"')

        $cfgName = "zip_" + [Guid]::NewGuid().ToString("N").Substring(0, 8) + ".cfg"
        $cfgPath = Join-Path $workDir $cfgName
        $p = $null
        try {
            [System.IO.File]::WriteAllLines($cfgPath, $cfgLines.ToArray(), [System.Text.Encoding]::ASCII)
            $psi = New-Object System.Diagnostics.ProcessStartInfo
            $psi.FileName = "curl.exe"
            $psi.Arguments = ((@($r.Extra) + @("-K", $cfgName)) -join " ")
            $psi.WorkingDirectory = $workDir
            $psi.UseShellExecute = $false
            $psi.CreateNoWindow = $false
            $p = [System.Diagnostics.Process]::Start($psi)
            if ($null -ne $p) {
                if (-not $p.WaitForExit(190000)) {
                    try { $p.Kill() } catch {}
                } elseif ($p.ExitCode -eq 0 -and [System.IO.File]::Exists($zipPath)) {
                    $ok = $true
                    break
                }
            }
        } finally {
            if ($null -ne $p) { try { $p.Dispose() } catch {} }
            try { if ([System.IO.File]::Exists($cfgPath)) { [System.IO.File]::Delete($cfgPath) } } catch {}
        }
    }
    if (-not $ok) { return $null }

    Write-Host "  Распаковка архива..." -ForegroundColor Cyan
    $extracted = $false
    $tarExe = Get-Command tar.exe -ErrorAction SilentlyContinue
    if ($tarExe) {
        try {
            & tar.exe -xf $zipPath -C $srcPath 2>$null
            if ($LASTEXITCODE -eq 0) { $extracted = $true }
        } catch {}
    }
    if (-not $extracted) {
        try {
            Remove-DirFast $srcPath
            New-Item -ItemType Directory -Force -Path $srcPath | Out-Null
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [System.IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $srcPath)
            $extracted = $true
        } catch {}
    }
    if (-not $extracted) { return $null }

    $adm = Get-ChildItem -LiteralPath $srcPath -Filter "install-laptop-admin.ps1" -Recurse -File -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $adm) { return $null }
    $root = $adm.DirectoryName
    if (-not [System.IO.File]::Exists((Join-Path $root "payload\UnityMeshVPN.exe"))) { return $null }
    return $root
}

$parallelOk = Test-CurlParallelSupport
$manifest = New-Object System.Collections.Generic.List[object]
$missing  = New-Object System.Collections.Generic.List[object]

if ($treeBlobs -and $parallelOk) {
    # [2/5] Build manifest & local SHA-1 reuse
    foreach ($entry in $treeBlobs) {
        $p = [string]$entry.path
        $include = ($p -eq "install-laptop-admin.ps1") -or
                   ($p -eq "install-laptop-user.ps1") -or
                   ($p.StartsWith("payload/") -and (-not $p.StartsWith("payload/src/")))
        if (-not $include) { continue }
        $relWin = $p.Replace("/", "\")
        $manifest.Add(@{
            Path     = $p
            RelWin   = $relWin
            Sha      = [string]$entry.sha
            Size     = [long]$entry.size
            DestPath = (Join-Path $stageDir $relWin)
        })
    }

    $selfDir = if ($selfBat) { Split-Path -Parent $selfBat } else { "" }
    $selfInUpdater = $selfDir -and ($selfDir.TrimEnd('\') -ieq $updaterDir.TrimEnd('\'))
    $geoCheckExists = [System.IO.File]::Exists((Join-Path $baseDir "geodata-lastcheck.txt"))

    Write-Host ("[2/5] Подготовка {0} файлов (SHA-1 проверка локальных копий)..." -f $manifest.Count) -ForegroundColor Cyan

    foreach ($m in $manifest) {
        $destParent = Split-Path -Parent $m.DestPath
        if ($destParent -and (-not [System.IO.Directory]::Exists($destParent))) {
            New-Item -ItemType Directory -Force -Path $destParent | Out-Null
        }

        $matchedSrc = ""
        if (-not $NoLocalReuse) {
            if ((-not $ForceUpdate) -and (-not $DryRun) -and $geoCheckExists -and
                ($m.Path -eq "payload/bin/geoip.dat" -or $m.Path -eq "payload/bin/geosite.dat")) {
                $localGeo = Join-Path $baseDir ($m.RelWin.Substring(8))
                if ([System.IO.File]::Exists($localGeo) -and ((New-Object System.IO.FileInfo($localGeo)).Length -gt 500000)) {
                    $matchedSrc = $localGeo
                }
            }

            if (-not $matchedSrc) {
                $candidates = New-Object System.Collections.Generic.List[string]
                if ($m.Path.StartsWith("payload/")) {
                    $candidates.Add((Join-Path $baseDir ($m.RelWin.Substring(8))))
                }
                if ($selfDir -and (-not $selfInUpdater)) {
                    $candidates.Add((Join-Path $selfDir $m.RelWin))
                }
                $candidates.Add((Join-Path $cacheDir $m.Sha))
                foreach ($cand in $candidates) {
                    if ([System.IO.File]::Exists($cand)) {
                        if ((Get-GitBlobSha $cand) -eq $m.Sha) {
                            $matchedSrc = $cand
                            break
                        }
                    }
                }
            }
        }

        if ($matchedSrc) {
            [System.IO.File]::Copy($matchedSrc, $m.DestPath, $true)
            $reusedCount++
            $reusedBytes += $m.Size
        } else {
            $missing.Add($m)
            $dlFileCount++
            $dlFileBytes += $m.Size
        }
    }

    if ($reusedCount -gt 0) {
        Write-Host ("  Локально/кеш переиспользовано: {0} файл(ов) (~{1:F1} МБ)" -f $reusedCount, ($reusedBytes / 1MB)) -ForegroundColor DarkGray
    }

    if ($missing.Count -gt 0) {
        Write-Host ("[3/5] Многопоточная загрузка {0} файл(ов) (~{1:F1} МБ, 8 потоков CDN)..." -f $missing.Count, ($dlFileBytes / 1MB)) -ForegroundColor Cyan

        [long]$chunkBytes = 4194304
        $jobs = New-Object System.Collections.Generic.List[object]
        $jobIdx = 0
        foreach ($m in $missing) {
            $rawUrl = "https://raw.githubusercontent.com/$ghRepo/$rawRef/$($m.Path)"
            $blobUrl = "https://api.github.com/repos/$ghRepo/git/blobs/$($m.Sha)"
            if ($m.Size -gt $chunkBytes) {
                $itemParts = New-Object System.Collections.Generic.List[object]
                [long]$offset = 0
                while ($offset -lt $m.Size) {
                    [long]$end = [Math]::Min($m.Size - 1, $offset + $chunkBytes - 1)
                    [long]$expLen = $end - $offset + 1
                    $partName = ("item_{0:D4}.part" -f $jobIdx)
                    $partObj = @{
                        Index        = $jobIdx
                        PartName     = $partName
                        PartPath     = (Join-Path $dlDir $partName)
                        RawUrl       = $rawUrl
                        BlobUrl      = $blobUrl
                        Start        = $offset
                        End          = $end
                        ExpectedSize = $expLen
                        Completed    = $false
                    }
                    $jobs.Add($partObj)
                    $itemParts.Add($partObj)
                    $jobIdx++
                    $offset = $end + 1
                }
                $m.Parts = $itemParts.ToArray()
            } else {
                $partName = ("item_{0:D4}.part" -f $jobIdx)
                $partObj = @{
                    Index        = $jobIdx
                    PartName     = $partName
                    PartPath     = (Join-Path $dlDir $partName)
                    RawUrl       = $rawUrl
                    BlobUrl      = $blobUrl
                    Start        = -1
                    End          = -1
                    ExpectedSize = $m.Size
                    Completed    = $false
                }
                $jobs.Add($partObj)
                $m.Parts = @($partObj)
                $jobIdx++
            }
        }

        [long]$completedBytesFixed = 0
        $maxAttempts = 3
        $rawSuccess = $false
        $swDl = [System.Diagnostics.Stopwatch]::StartNew()

        for ($att = 0; $att -lt $maxAttempts; $att++) {
            $pending = @($jobs | Where-Object { -not $_.Completed })
            if ($pending.Count -eq 0) {
                $rawSuccess = $true
                break
            }

            $routeIdx = if ($att -lt $orderedRoutes.Count) { $att } else { $orderedRoutes.Count - 1 }
            $route = $orderedRoutes[$routeIdx]
            if ($att -gt 0) {
                Write-Host ""
                Write-Host ("  Докачка {0} оставшихся фрагментов (попытка {1}/{2}, {3})..." -f $pending.Count, ($att + 1), $maxAttempts, $route.Label) -ForegroundColor Yellow
            }

            $cfgLines = New-Object System.Collections.Generic.List[string]
            for ($pi = 0; $pi -lt $pending.Count; $pi++) {
                $pj = $pending[$pi]
                try { if ([System.IO.File]::Exists($pj.PartPath)) { [System.IO.File]::Delete($pj.PartPath) } } catch {}
                if ($pi -gt 0) { $cfgLines.Add("next") }
                $cfgLines.Add('silent')
                $cfgLines.Add('show-error')
                $cfgLines.Add('fail')
                $cfgLines.Add('location')
                $cfgLines.Add('connect-timeout = 10')
                $cfgLines.Add('speed-limit = 16384')
                $cfgLines.Add('speed-time = 15')
                $cfgLines.Add(('header = "Authorization: Bearer ' + $safeToken + '"'))
                $cfgLines.Add('header = "User-Agent: UnityMeshVPN-Installer"')
                if (-not [string]::IsNullOrWhiteSpace([string]$route.Proxy)) { $cfgLines.Add(('proxy = "' + $route.Proxy + '"')) }
                if ($att -ge 1 -and $pj.Start -lt 0 -and $pj.BlobUrl) {
                    $cfgLines.Add('header = "Accept: application/vnd.github.raw+json"')
                    $cfgLines.Add(('url = "' + $pj.BlobUrl + '"'))
                } else {
                    $cfgLines.Add(('url = "' + $pj.RawUrl + '"'))
                    if ($pj.Start -ge 0) {
                        $cfgLines.Add(('range = "' + $pj.Start + '-' + $pj.End + '"'))
                    }
                }
                $cfgLines.Add(('output = "' + $pj.PartName + '"'))
            }

            $cfgName = "par_" + [Guid]::NewGuid().ToString("N").Substring(0, 8) + ".cfg"
            $cfgPath = Join-Path $dlDir $cfgName
            $p = $null
            try {
                [System.IO.File]::WriteAllLines($cfgPath, $cfgLines.ToArray(), [System.Text.Encoding]::ASCII)

                $cliArgs = @()
                if ($route.Extra -contains "-4") { $cliArgs += "-4" }
                $cliArgs += @("--parallel", "--parallel-max", "8", "-K", $cfgName)
                $psi = New-Object System.Diagnostics.ProcessStartInfo
                $psi.FileName = "curl.exe"
                $psi.Arguments = ($cliArgs -join " ")
                $psi.WorkingDirectory = $dlDir
                $psi.UseShellExecute = $false
                $psi.RedirectStandardError = $true
                $psi.CreateNoWindow = $true
                $p = [System.Diagnostics.Process]::Start($psi)
                if ($null -ne $p) {
                    $errTask = $p.StandardError.ReadToEndAsync()
                    $parDeadline = (Get-Date).AddSeconds(300)

                    while (-not $p.HasExited) {
                        if ((Get-Date) -ge $parDeadline) {
                            try { $p.Kill() } catch {}
                            break
                        }
                        [long]$curActive = 0
                        foreach ($pj in $pending) {
                            if ([System.IO.File]::Exists($pj.PartPath)) {
                                try { $curActive += (New-Object System.IO.FileInfo($pj.PartPath)).Length } catch {}
                            }
                        }
                        [long]$curTotal = [Math]::Min($dlFileBytes, ($completedBytesFixed + $curActive))
                        $sec = [Math]::Max(0.2, $swDl.Elapsed.TotalSeconds)
                        $mbps = ($curTotal / 1MB) / $sec
                        $pct = if ($dlFileBytes -gt 0) { [int][Math]::Min(100, ($curTotal * 100.0 / $dlFileBytes)) } else { 100 }
                        Write-Host -NoNewline ("`r  Загрузка: {0:F1} / {1:F1} МБ ({2}%) • {3:F1} МБ/с   " -f ($curTotal / 1MB), ($dlFileBytes / 1MB), $pct, $mbps)
                        Start-Sleep -Milliseconds 250
                    }
                    try { $null = $errTask.Wait(2000) } catch {}
                }
            } finally {
                if ($null -ne $p) { try { $p.Dispose() } catch {} }
                try { if ([System.IO.File]::Exists($cfgPath)) { [System.IO.File]::Delete($cfgPath) } } catch {}
            }

            foreach ($pj in $pending) {
                if ([System.IO.File]::Exists($pj.PartPath)) {
                    $len = (New-Object System.IO.FileInfo($pj.PartPath)).Length
                    if ($len -eq $pj.ExpectedSize) {
                        $pj.Completed = $true
                        $completedBytesFixed += $pj.ExpectedSize
                    } else {
                        try { [System.IO.File]::Delete($pj.PartPath) } catch {}
                    }
                }
            }

            if (-not ($jobs | Where-Object { -not $_.Completed })) {
                $rawSuccess = $true
                break
            }
        }

        if ($rawSuccess) {
            $secFinal = [Math]::Max(0.1, $swDl.Elapsed.TotalSeconds)
            Write-Host ("`r  Загрузка: {0:F1} / {0:F1} МБ (100%) • {1:F1} МБ/с   " -f ($dlFileBytes / 1MB), (($dlFileBytes / 1MB) / $secFinal)) -ForegroundColor Green

            $verifyOk = $true
            $copyBuf = New-Object byte[] 1048576
            foreach ($m in $missing) {
                $outFs = $null
                try {
                    if ($m.Parts.Count -eq 1) {
                        [System.IO.File]::Copy($m.Parts[0].PartPath, $m.DestPath, $true)
                    } else {
                        $outFs = [System.IO.File]::Create($m.DestPath)
                        foreach ($pt in $m.Parts) {
                            $inFs = [System.IO.File]::OpenRead($pt.PartPath)
                            try {
                                while ($true) {
                                    $rBytes = $inFs.Read($copyBuf, 0, $copyBuf.Length)
                                    if ($rBytes -le 0) { break }
                                    $outFs.Write($copyBuf, 0, $rBytes)
                                }
                            } finally {
                                $inFs.Dispose()
                            }
                        }
                    }
                } finally {
                    if ($outFs) { $outFs.Dispose() }
                }

                $actualSha = Get-GitBlobSha $m.DestPath
                if ($actualSha -ne $m.Sha) {
                    Write-Host ("  [ПРЕДУПРЕЖДЕНИЕ] Ошибка SHA-1 для {0}" -f $m.Path) -ForegroundColor Yellow
                    $verifyOk = $false
                    break
                }
                if ($m.Size -ge 1048576) {
                    $cPath = Join-Path $cacheDir $m.Sha
                    if (-not [System.IO.File]::Exists($cPath)) {
                        try { [System.IO.File]::Copy($m.DestPath, $cPath, $true) } catch {}
                    }
                }
            }
            if (-not $verifyOk) {
                $stageDir = Invoke-ZipballFallback
                $usedFallbackZip = $true
            }
        } else {
            Write-Host ""
            $stageDir = Invoke-ZipballFallback
            $usedFallbackZip = $true
        }
    } else {
        Write-Host "[3/5] Все файлы уже в наличии — загрузка с GitHub не требуется." -ForegroundColor Green
    }
} else {
    Write-Host "[2/5] Список файлов недоступен — скачиваю архив репозитория..." -ForegroundColor Cyan
    Write-Host "[3/5] Загрузка и быстрая распаковка архива..." -ForegroundColor Cyan
    $stageDir = Invoke-ZipballFallback
    $usedFallbackZip = $true
}

Remove-DirFast $dlDir

if ([string]::IsNullOrWhiteSpace($stageDir) -or
    (-not [System.IO.File]::Exists((Join-Path $stageDir "install-laptop-admin.ps1"))) -or
    (-not [System.IO.File]::Exists((Join-Path $stageDir "install-laptop-user.ps1"))) -or
    (-not [System.IO.File]::Exists((Join-Path $stageDir "payload\UnityMeshVPN.exe")))) {
    Write-Host ""
    Write-Host "[ОШИБКА] Не удалось скачать или проверить файлы UnityMesh VPN с GitHub." -ForegroundColor Red
    Write-Host "Проверьте подключение к интернету и токен GH_TOKEN (Access: Contents Read-only для $ghRepo)."
    Write-Host "Кеш уже скачанных больших файлов сохранён — повторный запуск докачает только остаток." -ForegroundColor DarkGray
    Pause-IfNeeded -IsError
    exit 1
}

try {
    Get-ChildItem -LiteralPath $stageDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
} catch {}

if ($DryRun) {
    $swTotal.Stop()
    Write-Host ""
    Write-Host ("DRY_RUN_OK: files={0} downloaded={1:F2}MB reused={2:F2}MB fallbackZip={3} elapsed={4:F2}s" -f $manifest.Count, ($dlFileBytes / 1MB), ($reusedBytes / 1MB), $usedFallbackZip, $swTotal.Elapsed.TotalSeconds) -ForegroundColor Green
    Remove-DirFast $workDir
    exit 0
}

# [4/5] Elevated service install + user setup
Write-Host ""
Write-Host "[4/5] Запрос прав администратора UAC, установка службы и запуск..." -ForegroundColor Cyan
$admScript = Join-Path $stageDir "install-laptop-admin.ps1"
$uacExit = 1
$pAdm = $null
try {
    $pAdm = Start-Process -FilePath "powershell.exe" -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File "' + $admScript + '"')
    if ($null -ne $pAdm) { $uacExit = $pAdm.ExitCode }
} catch {
    Write-Host ("[ОШИБКА] Не удалось запросить права администратора: " + $_.Exception.Message) -ForegroundColor Red
    $uacExit = 1
} finally {
    if ($null -ne $pAdm) { try { $pAdm.Dispose() } catch {} }
}

if ($uacExit -ne 0) {
    if ($uacExit -eq 2 -and [System.IO.File]::Exists((Join-Path $baseDir "UnityMeshVPN.exe"))) {
        Write-Host "  [ПРЕДУПРЕЖДЕНИЕ] Служба установлена, но VPN ещё завершает подключение. Продолжаю настройку ярлыков..." -ForegroundColor Yellow
    } else {
        Write-Host ("[ОШИБКА] Не удалось установить службу (код {0}; возможно, отклонено окно UAC)." -f $uacExit) -ForegroundColor Red
        Remove-DirFast $workDir
        Pause-IfNeeded -IsError
        exit 1
    }
}

$usrScript = Join-Path $stageDir "install-laptop-user.ps1"
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $usrScript
if ($LASTEXITCODE -ne 0) {
    Write-Host "[ОШИБКА] Служба установлена, но не удалось создать ярлыки или запустить окно." -ForegroundColor Red
    Remove-DirFast $workDir
    Pause-IfNeeded -IsError
    exit 1
}

# [5/5] Updater shortcut sync & cleanup
Write-Host ""
Write-Host "[5/5] Настройка ярлыка обновления и очистка временных файлов..." -ForegroundColor Cyan
try {
    New-Item -ItemType Directory -Force -Path $updaterDir | Out-Null
    if ($selfBat -and [System.IO.File]::Exists($selfBat) -and ($selfBat -ine $updaterBat)) {
        [System.IO.File]::Copy($selfBat, $updaterBat, $true)
    }
    $wsh = New-Object -ComObject WScript.Shell
    $lnk = Join-Path ([Environment]::GetFolderPath("Programs")) "Обновить UnityMesh VPN.lnk"
    $sc = $wsh.CreateShortcut($lnk)
    $ps1 = Join-Path $baseDir "update-from-github.ps1"
    if ([System.IO.File]::Exists($ps1)) {
        $sc.TargetPath = "powershell.exe"
        $sc.Arguments = ('-NoProfile -ExecutionPolicy Bypass -File "' + $ps1 + '"')
        $sc.WorkingDirectory = $baseDir
    } else {
        $sc.TargetPath = $updaterBat
        $sc.WorkingDirectory = $updaterDir
    }
    $ico = Join-Path $baseDir "app.ico"
    if ([System.IO.File]::Exists($ico)) {
        $sc.IconLocation = "$ico,0"
    }
    $sc.Description = "Проверить и установить обновление UnityMesh VPN с GitHub"
    $sc.Save()
} catch {
    Write-Warning ("Не удалось обновить ярлык обновления: " + $_.Exception.Message)
}

Remove-DirFast $workDir
$swTotal.Stop()

Write-Host ""
Write-Host "==================================================" -ForegroundColor Green
Write-Host ("  ГОТОВО! UnityMesh VPN установлен за {0:F1} сек." -f $swTotal.Elapsed.TotalSeconds) -ForegroundColor Green
Write-Host "  Ярлык добавлен на Рабочий стол и в меню Пуск." -ForegroundColor Green
Write-Host "==================================================" -ForegroundColor Green
Pause-IfNeeded -Seconds 5
exit 0
