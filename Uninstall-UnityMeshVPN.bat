@echo off
chcp 65001 >nul
setlocal
title Полное удаление UnityMesh VPN

echo Останавливаем UnityMesh VPN и очищаем все службы, прокси и файлы...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Get-Process -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue; $src = 'C:\Users\Public\Documents\UnityMeshVPN\uninstall-admin.ps1'; if (-not (Test-Path -LiteralPath $src)) { $src = Join-Path '%~dp0' 'payload\uninstall-admin.ps1' }; if (-not (Test-Path -LiteralPath $src)) { Write-Host 'Uninstall script not found:' $src; exit 0 }; $tmp = Join-Path $env:TEMP ('UnityMeshVPN-Uninstall-' + [Guid]::NewGuid().ToString('N') + '.ps1'); try { Copy-Item -LiteralPath $src -Destination $tmp -Force; $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $tmp + [char]34); exit $p.ExitCode } catch { Write-Host $_.Exception.Message; exit 1 } finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue } }"
if errorlevel 1 goto :uninst_fail

echo.
echo Готово! UnityMesh VPN полностью удалён; браузеры, Spotify и DNS восстановлены.
pause
exit /b 0

:uninst_fail
echo.
echo [ОШИБКА] Удаление не завершилось. Возможно, окно UAC было отклонено.
pause
exit /b 1
