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
Get-ChildItem -Path $stageRoot -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

Write-Output "[2/5] Stopping any previous UnityMeshVPN processes..."
Get-Process -Name "UnityMeshVPN" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$oldTask = Get-ScheduledTask -TaskName "UnityMeshVPN" -ErrorAction SilentlyContinue
if ($oldTask) {
    Stop-ScheduledTask -TaskName "UnityMeshVPN" -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
}
Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -eq "$targetDir\bin\xray.exe" -or $_.ExecutablePath -eq "$targetDir\bin\sing-box.exe"
} | ForEach-Object {
    Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 300

Write-Output "[3/5] Installing files to $targetDir..."
New-Item -ItemType Directory -Force -Path $targetDir, "$targetDir\bin", "$targetDir\src", "$targetDir\logs" | Out-Null

Get-ChildItem -Path $payloadDir -Recurse -File | ForEach-Object {
    $rel = $_.FullName.Substring($payloadDir.Length).TrimStart('\')
    $dest = Join-Path $targetDir $rel
    $destParent = Split-Path -Parent $dest
    if (-not (Test-Path $destParent)) {
        New-Item -ItemType Directory -Force -Path $destParent | Out-Null
    }
    Copy-Item -Path $_.FullName -Destination $dest -Force
}
Get-ChildItem -Path $targetDir -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

Write-Output "[4/5] Configuring Spotify proxy (:10811) if installed..."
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

Write-Output "[5/5] Registering and starting UnityMeshVPN service..."
& "$targetDir\install-admin.ps1"
$ec = $LASTEXITCODE
exit $ec
