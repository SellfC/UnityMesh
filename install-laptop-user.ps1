$ErrorActionPreference = 'Continue'
$targetDir = "C:\Users\Public\Documents\UnityMeshVPN"
$exePath = "$targetDir\UnityMeshVPN.exe"
$icoPath = "$targetDir\app.ico"

if (-not (Test-Path $exePath)) {
    Write-Error "UnityMeshVPN.exe not found at $exePath"
    exit 1
}

try {
    $wsh = New-Object -ComObject WScript.Shell
    $desktopDir = [Environment]::GetFolderPath("Desktop")
    $startMenuDir = Join-Path ([Environment]::GetFolderPath("Programs")) ""

    foreach ($lnkPath in @(
        (Join-Path $desktopDir "UnityMesh VPN.lnk"),
        (Join-Path $startMenuDir "UnityMesh VPN.lnk")
    )) {
        $sc = $wsh.CreateShortcut($lnkPath)
        $sc.TargetPath = $exePath
        $sc.WorkingDirectory = $targetDir
        if (Test-Path $icoPath) {
            $sc.IconLocation = "$icoPath,0"
        }
        $sc.Description = "UnityMesh VPN (FI-Laptop)"
        $sc.Save()
        Write-Output "Created shortcut: $lnkPath"
    }
} catch {
    Write-Warning "Failed to create shortcuts: $_"
}

try {
    $runPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    if (-not (Test-Path $runPath)) {
        New-Item -Path $runPath -Force | Out-Null
    }
    Set-ItemProperty -Path $runPath -Name "UnityMeshVPN" -Value "`"$exePath`" --minimized" -Type String
    $saPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
    if (Test-Path $saPath) {
        Remove-ItemProperty -Path $saPath -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
    }
    Write-Output "Enabled Windows startup autostart."
} catch {
    Write-Warning "Failed to configure HKCU Run entry: $_"
}

try {
    Start-Process explorer.exe -ArgumentList $exePath
    Write-Output "Launched UnityMesh VPN GUI."
} catch {
    Write-Warning "Failed to launch UnityMeshVPN.exe: $_"
}
