param(
    [switch]$IsUpdate
)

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

    $iconLocPath = $icoPath
    if (Test-Path -LiteralPath $icoPath) {
        try {
            $icoBytes = [System.IO.File]::ReadAllBytes($icoPath)
            $sha = [System.Security.Cryptography.SHA256]::Create()
            try {
                $hashBytes = $sha.ComputeHash($icoBytes)
            } finally {
                $sha.Dispose()
            }
            $sha8 = ([BitConverter]::ToString($hashBytes, 0, 4)).Replace("-", "").ToLowerInvariant()
            $iconsDir = Join-Path (Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater") "icons"
            New-Item -ItemType Directory -Force -Path $iconsDir | Out-Null
            $verIco = Join-Path $iconsDir ("app-" + $sha8 + ".ico")
            if ((-not (Test-Path -LiteralPath $verIco)) -or ((Get-Item -LiteralPath $verIco).Length -ne $icoBytes.Length)) {
                [System.IO.File]::WriteAllBytes($verIco, $icoBytes)
            }
            Get-ChildItem -LiteralPath $iconsDir -Filter "app-*.ico" -ErrorAction SilentlyContinue | ForEach-Object {
                if ($_.FullName -ne $verIco) {
                    Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
                }
            }
            $iconLocPath = $verIco
        } catch {}
    }

    $desktopLnk = Join-Path $desktopDir "UnityMesh VPN.lnk"
    if ((-not $IsUpdate) -or (Test-Path -LiteralPath $desktopLnk)) {
        $sc = $wsh.CreateShortcut($desktopLnk)
        if (-not $IsUpdate) {
            $sc.TargetPath = $exePath
            $sc.WorkingDirectory = $targetDir
            $sc.Description = "UnityMesh VPN (FI-Laptop)"
        }
        if (Test-Path $iconLocPath) {
            $sc.IconLocation = "$iconLocPath,0"
        }
        $sc.Save()
        Write-Output $(if ($IsUpdate) { "Updated shortcut icon: $desktopLnk" } else { "Created shortcut: $desktopLnk" })
    }
    $startMenuLnk = Join-Path $startMenuDir "UnityMesh VPN.lnk"
    $scMenu = $wsh.CreateShortcut($startMenuLnk)
    $scMenu.TargetPath = $exePath
    $scMenu.WorkingDirectory = $targetDir
    if (Test-Path $iconLocPath) {
        $scMenu.IconLocation = "$iconLocPath,0"
    }
    $scMenu.Description = "UnityMesh VPN (FI-Laptop)"
    $scMenu.Save()
    Write-Output "Created shortcut: $startMenuLnk"
    $updaterBat = Join-Path $env:LOCALAPPDATA "UnityMeshVPN-Updater\Update-UnityMeshVPN.bat"
    $updaterPs1 = "$targetDir\update-from-github.ps1"
    if ((Test-Path -LiteralPath $updaterBat) -and (Test-Path -LiteralPath $updaterPs1)) {
        $updLnk = Join-Path $startMenuDir "Обновить UnityMesh VPN.lnk"
        $usc = $wsh.CreateShortcut($updLnk)
        $usc.TargetPath = "powershell.exe"
        $usc.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$updaterPs1`""
        $usc.WorkingDirectory = $targetDir
        if (Test-Path $iconLocPath) {
            $usc.IconLocation = "$iconLocPath,0"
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
        if (Test-Path $iconLocPath) {
            $rsc.IconLocation = "$iconLocPath,0"
        }
        $rsc.Description = "Полностью удалить UnityMesh VPN и восстановить настройки сети"
        $rsc.Save()
        Write-Output "Created uninstall shortcut: $remLnk"
    }
    $pinnedDir = Join-Path $env:APPDATA "Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
    if ((Test-Path -LiteralPath $pinnedDir) -and (Test-Path -LiteralPath $iconLocPath)) {
        Get-ChildItem -LiteralPath $pinnedDir -Filter "*.lnk" -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $psc = $wsh.CreateShortcut($_.FullName)
                if ([string]$psc.TargetPath -like "*UnityMeshVPN*") {
                    $psc.IconLocation = "$iconLocPath,0"
                    $psc.Save()
                }
            } catch {}
        }
    }
    if (-not ("UnityMeshShellNotify" -as [type])) {
        Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class UnityMeshShellNotify { [DllImport("shell32.dll")] public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2); }' -ErrorAction SilentlyContinue
    }
    if ("UnityMeshShellNotify" -as [type]) {
        [UnityMeshShellNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
    }
} catch {
    Write-Warning "Failed to create shortcuts: $_"
}

try {
    $runPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    if (-not $IsUpdate) {
        if (-not (Test-Path $runPath)) {
            New-Item -Path $runPath -Force | Out-Null
        }
        Set-ItemProperty -Path $runPath -Name "UnityMeshVPN" -Value "`"$exePath`" --minimized" -Type String
        $saPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
        if (Test-Path $saPath) {
            Remove-ItemProperty -Path $saPath -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
        }
        Write-Output "Enabled Windows startup autostart."
    } elseif (Test-Path $runPath) {
        $existingRun = Get-ItemProperty -Path $runPath -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
        if ($null -ne $existingRun) {
            Set-ItemProperty -Path $runPath -Name "UnityMeshVPN" -Value "`"$exePath`" --minimized" -Type String
            Write-Output "Preserved existing Windows startup autostart."
        }
    }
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
