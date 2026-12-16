$ErrorActionPreference = 'Continue'
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Error "install-laptop-admin.ps1 must run as Administrator."
    exit 1
}

$stageRoot = $PSScriptRoot
$payloadDir = Join-Path $stageRoot "payload"
$targetDir = "C:\Users\Public\Documents\UnityMeshVPN"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

Write-Output "[1/5] Unblocking installer files..."
Get-ChildItem -LiteralPath $stageRoot -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

Write-Output "[2/5] Stopping any previous UnityMeshVPN processes..."
Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$oldSvc = Get-Service -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
if ($oldSvc) {
    if ($oldSvc.Status -ne 'Stopped') {
        Stop-Service -Name "UnityMeshVPN" -Force -ErrorAction SilentlyContinue
        try { $oldSvc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(8)) } catch {}
    }
}
Get-Process -Name "UnityMeshService" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$oldTask = Get-ScheduledTask -TaskName "UnityMeshVPN" -ErrorAction SilentlyContinue
if ($oldTask) {
    Stop-ScheduledTask -TaskName "UnityMeshVPN" -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
}
Get-CimInstance Win32_Process -Filter "Name='UnityMeshService.exe' OR Name='xray.exe' OR Name='sing-box.exe' OR Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -eq "$targetDir\UnityMeshService.exe" -or
    $_.ExecutablePath -eq "$targetDir\bin\xray.exe" -or
    $_.ExecutablePath -eq "$targetDir\bin\sing-box.exe" -or
    ($_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\(run-vpn|logs\\geodata-worker)\.ps1'))
} | ForEach-Object {
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
}
$stopDeadline = (Get-Date).AddSeconds(6)
while ((Get-Date) -lt $stopDeadline) {
    $guiAlive = Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
    $svcAlive = Get-Process -Name "UnityMeshService" -ErrorAction SilentlyContinue
    $coreAlive = Get-CimInstance Win32_Process -Filter "Name='xray.exe' OR Name='sing-box.exe' OR Name='powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -eq "$targetDir\bin\xray.exe" -or
        $_.ExecutablePath -eq "$targetDir\bin\sing-box.exe" -or
        ($_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\(run-vpn|logs\\geodata-worker)\.ps1'))
    }
    if (-not $guiAlive -and -not $svcAlive -and -not $coreAlive) { break }
    Start-Sleep -Milliseconds 200
}

Write-Output "[3/5] Installing files to $targetDir..."
New-Item -ItemType Directory -Force -Path $targetDir, "$targetDir\bin", "$targetDir\src", "$targetDir\logs" | Out-Null

$copyFiles = @(Get-ChildItem -LiteralPath $payloadDir -Recurse -File | Sort-Object { if ($_.Name -eq "version.txt") { 1 } else { 0 } })
foreach ($cf in $copyFiles) {
    $rel = $cf.FullName.Substring($payloadDir.Length).TrimStart('\')
    $dest = Join-Path $targetDir $rel
    $destParent = Split-Path -Parent $dest
    if (-not (Test-Path -LiteralPath $destParent)) {
        New-Item -ItemType Directory -Force -Path $destParent | Out-Null
    }
    for ($copyAttempt = 1; $copyAttempt -le 5; $copyAttempt++) {
        try {
            Copy-Item -LiteralPath $cf.FullName -Destination $dest -Force -ErrorAction Stop
            break
        } catch {
            if ($copyAttempt -ge 5) { throw }
            Start-Sleep -Milliseconds 300
        }
    }
}
Get-ChildItem -LiteralPath $targetDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

Write-Output "[4/5] Configuring Spotify proxy (:10811) if installed..."
$configureSpotify = $true
$stateJsonPath = Join-Path $targetDir "state.json"
if (Test-Path -LiteralPath $stateJsonPath -PathType Leaf) {
    try {
        $stObj = (Get-Content -LiteralPath $stateJsonPath -Raw -Encoding UTF8) | ConvertFrom-Json
        if ($stObj -and $stObj.apps) {
            $spEntry = $stObj.apps | Where-Object { $_.id -eq "spotify" } | Select-Object -First 1
            if ($null -ne $spEntry -and $null -ne $spEntry.enabled -and (-not [bool]$spEntry.enabled)) {
                $configureSpotify = $false
            }
        }
    } catch {}
}
if ($configureSpotify) {
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        $prefPaths = @("$u\AppData\Roaming\Spotify\prefs")
        Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object {
            $prefPaths += $_.FullName
        }
        foreach ($spPrefs in $prefPaths) {
            $spDir = Split-Path -Parent $spPrefs
            if (Test-Path $spPrefs) {
                $lines = Get-Content -Path $spPrefs -Encoding UTF8 -ErrorAction SilentlyContinue
                $kept = @($lines | Where-Object { $_ -notmatch '^network\.proxy\.(addr|mode|type)=' })
                $kept += 'network.proxy.addr="127.0.0.1:10811@socks5"'
                $kept += 'network.proxy.mode=4'
                [System.IO.File]::WriteAllLines($spPrefs, $kept, $utf8NoBom)
                Write-Output "Configured Spotify prefs: $spPrefs"
            } elseif (Test-Path $spDir) {
                $initLines = @(
                    'network.proxy.addr="127.0.0.1:10811@socks5"',
                    'network.proxy.mode=4'
                )
                [System.IO.File]::WriteAllLines($spPrefs, $initLines, $utf8NoBom)
                Write-Output "Created Spotify prefs: $spPrefs"
            }
        }
    }
} else {
    Write-Output "Skipped Spotify proxy prefs (disabled in state.json)."
}

Write-Output "[5/5] Registering and starting UnityMeshVPN service..."
& "$targetDir\install-admin.ps1"
$ec = $LASTEXITCODE
exit $ec
