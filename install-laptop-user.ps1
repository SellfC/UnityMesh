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
    $updaterBat = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater\Update-UnityMeshVPN.bat"
    $updaterPs1 = "$targetDir\update-from-github.ps1"
    if ((Test-Path -LiteralPath $updaterBat) -and (Test-Path -LiteralPath $updaterPs1)) {
        $updLnk = Join-Path $startMenuDir "Обновить UnityMesh VPN.lnk"
        $usc = $wsh.CreateShortcut($updLnk)
        $usc.TargetPath = "powershell.exe"
        $usc.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$updaterPs1`""
        $usc.WorkingDirectory = $targetDir
        if (Test-Path $icoPath) {
            $usc.IconLocation = "$icoPath,0"
        }
        $usc.Description = "Проверить и установить обновление UnityMesh VPN с GitHub"
        $usc.Save()
        Write-Output "Updated shortcut: $updLnk"
    }
    $uninstCmd = "$targetDir\Uninstall-UnityMeshVPN.cmd"
    if ((Test-Path -LiteralPath $exePath) -or (Test-Path -LiteralPath $uninstCmd)) {
        $remLnk = Join-Path $startMenuDir "Удалить UnityMesh VPN.lnk"
        $rsc = $wsh.CreateShortcut($remLnk)
        if (Test-Path -LiteralPath $exePath) {
            $rsc.TargetPath = $exePath
            $rsc.Arguments = "--uninstall"
        } else {
            $rsc.TargetPath = $uninstCmd
        }
        $rsc.WorkingDirectory = $env:USERPROFILE
        if (Test-Path $icoPath) {
            $rsc.IconLocation = "$icoPath,0"
        }
        $rsc.Description = "Полностью удалить UnityMesh VPN и восстановить настройки сети"
        $rsc.Save()
        Write-Output "Created uninstall shortcut: $remLnk"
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
    Start-Process -FilePath $exePath -WorkingDirectory $targetDir | Out-Null
    Write-Output "Launched UnityMesh VPN GUI."
} catch {
    try {
        Start-Process explorer.exe -ArgumentList $exePath | Out-Null
        Write-Output "Launched UnityMesh VPN GUI via explorer."
    } catch {
        Write-Warning "Failed to launch UnityMeshVPN.exe: $_"
    }
}
