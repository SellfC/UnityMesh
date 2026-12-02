@echo off
chcp 65001 >nul
setlocal
title Полное удаление UnityMesh VPN

if /i "%~dp0"=="C:\Users\Public\Documents\UnityMeshVPN\" if /i not "%~1"=="--relocated" (
    copy /y "%~f0" "%TEMP%\UnityMeshVPN-Uninstall.cmd" >nul 2>&1
    if exist "%TEMP%\UnityMeshVPN-Uninstall.cmd" (
        cmd.exe /c ""%TEMP%\UnityMeshVPN-Uninstall.cmd" --relocated %*"
        del /f /q "%TEMP%\UnityMeshVPN-Uninstall.cmd" >nul 2>&1
        exit /b %ERRORLEVEL%
    )
)

set "SILENT=0"
if /i "%~1"=="--silent" set "SILENT=1"
if /i "%~2"=="--silent" set "SILENT=1"

echo ==================================================
echo   UnityMesh VPN — Полное удаление
echo ==================================================
echo.
echo Останавливаем UnityMesh VPN, службу, NRPT, прокси и очищаем все файлы...
echo (При необходимости подтвердите запрос прав администратора UAC.)
echo.

powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Get-Process -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue; $src = 'C:\Users\Public\Documents\UnityMeshVPN\uninstall-admin.ps1'; if (-not (Test-Path -LiteralPath $src)) { $alt = Join-Path '%~dp0' 'uninstall-admin.ps1'; if (Test-Path -LiteralPath $alt) { $src = $alt } else { $alt2 = Join-Path '%~dp0' 'payload\uninstall-admin.ps1'; if (Test-Path -LiteralPath $alt2) { $src = $alt2 } } }; if (-not (Test-Path -LiteralPath $src)) { Write-Host 'Скрипт удаления не найден — папка программы уже отсутствует.' -ForegroundColor Yellow; exit 0 }; $tmp = Join-Path $env:TEMP ('UnityMeshVPN-Uninstall-' + [Guid]::NewGuid().ToString('N') + '.ps1'); try { Copy-Item -LiteralPath $src -Destination $tmp -Force; $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $tmp + [char]34); exit $p.ExitCode } catch { Write-Host $_.Exception.Message -ForegroundColor Red; exit 1 } finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue } }"
if errorlevel 1 goto :uninst_fail

echo.
echo ==================================================
echo   ГОТОВО! UnityMesh VPN полностью удалён.
echo   Служба, правила NRPT, Wintun, прокси браузеров,
echo   Spotify и DNS полностью очищены и восстановлены.
echo ==================================================
if "%SILENT%"=="0" pause
exit /b 0

:uninst_fail
echo.
echo [ОШИБКА] Удаление не завершилось. Возможно, окно UAC было отклонено.
if "%SILENT%"=="0" pause
exit /b 1
