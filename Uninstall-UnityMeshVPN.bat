@echo off
chcp 65001 >nul
setlocal
title Удаление UnityMesh VPN

echo Удаление службы UnityMesh VPN и очистка настроек прокси...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue; $u = 'C:\Users\Public\Documents\UnityMeshVPN\uninstall-admin.ps1'; if (-not (Test-Path -LiteralPath $u)) { Write-Host 'Uninstall script not found:' $u; exit 0 }; try { $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $u + [char]34); exit $p.ExitCode } catch { Write-Host $_.Exception.Message; exit 1 }"
if errorlevel 1 goto :uninst_fail

echo.
echo Готово! Настройки браузеров, Spotify и DNS полностью восстановлены.
pause
exit /b 0

:uninst_fail
echo.
echo [ОШИБКА] Удаление не завершилось. Возможно, окно UAC было отклонено.
pause
exit /b 1
