@echo off
chcp 65001 >nul
setlocal
title Установка UnityMesh VPN
set "UM_DIR=%~dp0"
cd /d "%UM_DIR%"

if not exist "%UM_DIR%payload\UnityMeshVPN.exe" goto :no_payload

echo ==================================================
echo   Установка UnityMesh VPN для ноутбука...
echo ==================================================
echo.
echo [1/2] Запрос прав администратора UAC для установки службы...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$f = Join-Path $env:UM_DIR 'install-laptop-admin.ps1'; if (-not (Test-Path -LiteralPath $f)) { Write-Host 'File not found:' $f; exit 3 }; try { $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $f + [char]34); exit $p.ExitCode } catch { Write-Host $_.Exception.Message; exit 1 }"
set "ADM_EC=%ERRORLEVEL%"
if not "%ADM_EC%"=="0" if not "%ADM_EC%"=="2" goto :uac_fail
if "%ADM_EC%"=="2" echo [ПРЕДУПРЕЖДЕНИЕ] Служба установлена, но VPN ещё завершает подключение. Продолжаю настройку...

echo.
echo [2/2] Создание ярлыков, автозагрузки и запуск окна...
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%UM_DIR%install-laptop-user.ps1"
if errorlevel 1 goto :user_fail

echo.
echo ==================================================
echo   Готово! UnityMesh VPN установлен и запущен.
echo   Все браузеры настроены автоматически.
echo   Игры Fortnite, CS2, Roblox идут напрямую.
echo ==================================================
timeout /t 4 >nul
exit /b 0

:no_payload
echo [ОШИБКА] Не найдена папка payload!
echo Сначала ПОЛНОСТЬЮ распакуйте ZIP-архив в любую папку, а затем запустите Setup-UnityMeshVPN.bat.
pause
exit /b 1

:uac_fail
echo.
echo [ОШИБКА] Установка службы не завершилась. Возможно, окно UAC было отклонено.
pause
exit /b 1

:user_fail
echo.
echo [ОШИБКА] Служба установлена, но не удалось создать ярлыки или запустить окно.
pause
exit /b 1
