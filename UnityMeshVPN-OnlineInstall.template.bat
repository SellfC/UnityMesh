@echo off
chcp 65001 >nul
setlocal
title Установка / Обновление UnityMesh VPN

set "GH_REPO=SellfC/UnityMesh"
set "GH_BRANCH=main"
set "GH_TOKEN=PASTE_YOUR_READONLY_GITHUB_TOKEN_HERE"

set "NO_PAUSE=0"
if /i "%~1"=="--no-pause" set "NO_PAUSE=1"

set "WORK_DIR=%LOCALAPPDATA%\UnityMeshVPN-Setup"
set "ZIP_FILE=%WORK_DIR%\repo.zip"
set "SRC_DIR=%WORK_DIR%\src"
set "UPDATER_DIR=%LOCALAPPDATA%\UnityMeshVPN-Updater"
set "UPDATER_BAT=%UPDATER_DIR%\Update-UnityMeshVPN.bat"

echo ==================================================
echo   UnityMesh VPN — Онлайн-установка и обновление
echo ==================================================
echo.

if "%GH_TOKEN%"=="" goto :missing_token
if "%GH_TOKEN%"=="PASTE_YOUR_READONLY_GITHUB_TOKEN_HERE" goto :missing_token

echo [1/6] Скачивание актуальной версии с GitHub (%GH_REPO%)...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "if (Test-Path -LiteralPath $env:WORK_DIR) { Remove-Item -LiteralPath $env:WORK_DIR -Recurse -Force -ErrorAction SilentlyContinue }; New-Item -ItemType Directory -Force -Path $env:WORK_DIR, $env:SRC_DIR | Out-Null"

set "API_URL=https://api.github.com/repos/%GH_REPO%/zipball/%GH_BRANCH%"
curl.exe -fL --retry 2 --connect-timeout 15 -H "Accept: application/vnd.github+json" -H "Authorization: Bearer %GH_TOKEN%" -H "User-Agent: UnityMeshVPN-Installer" "%API_URL%" -o "%ZIP_FILE%"
if errorlevel 1 (
    echo Прямое скачивание не удалось, пробую через локальный прокси 127.0.0.1:10813...
    curl.exe -fL --retry 2 --connect-timeout 15 -x http://127.0.0.1:10813 -H "Accept: application/vnd.github+json" -H "Authorization: Bearer %GH_TOKEN%" -H "User-Agent: UnityMeshVPN-Installer" "%API_URL%" -o "%ZIP_FILE%"
    if errorlevel 1 goto :download_fail
)

echo.
echo [2/6] Распаковка архива во временную папку...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; Expand-Archive -LiteralPath $env:ZIP_FILE -DestinationPath $env:SRC_DIR -Force; $adm = Get-ChildItem -LiteralPath $env:SRC_DIR -Filter 'install-laptop-admin.ps1' -Recurse -File | Select-Object -First 1; if (-not $adm) { Write-Error 'В архиве не найден install-laptop-admin.ps1'; exit 3 }; $root = $adm.DirectoryName; if (-not (Test-Path -LiteralPath (Join-Path $root 'payload\UnityMeshVPN.exe'))) { Write-Error 'В архиве не найден payload\UnityMeshVPN.exe'; exit 4 }; Get-ChildItem -LiteralPath $root -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue; [System.IO.File]::WriteAllText((Join-Path $env:WORK_DIR 'stage_dir.txt'), $root, (New-Object System.Text.UTF8Encoding($false)))"
if errorlevel 1 goto :extract_fail

set "STAGE_DIR="
for /f "usebackq delims=" %%i in ("%WORK_DIR%\stage_dir.txt") do set "STAGE_DIR=%%i"
if "%STAGE_DIR%"=="" goto :extract_fail

echo.
echo [3/6] Запрос прав администратора UAC и установка службы...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$f = Join-Path $env:STAGE_DIR 'install-laptop-admin.ps1'; try { $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $f + [char]34); exit $p.ExitCode } catch { Write-Host $_.Exception.Message; exit 1 }"
if errorlevel 1 goto :uac_fail

echo.
echo [4/6] Создание ярлыков, автозагрузки и запуск окна...
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%STAGE_DIR%\install-laptop-user.ps1"
if errorlevel 1 goto :user_fail

echo.
echo [5/6] Сохранение ярлыка обновления в меню Пуск...
set "SELF_BAT=%~f0"
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-Item -ItemType Directory -Force -Path $env:UPDATER_DIR | Out-Null; $src = $env:SELF_BAT; $dst = $env:UPDATER_BAT; if ($src -ine $dst) { Copy-Item -LiteralPath $src -Destination $dst -Force }; $wsh = New-Object -ComObject WScript.Shell; $lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Обновить UnityMesh VPN.lnk'; $sc = $wsh.CreateShortcut($lnk); $sc.TargetPath = $dst; $sc.WorkingDirectory = $env:UPDATER_DIR; $ico = 'C:\Users\Public\Documents\UnityMeshVPN\app.ico'; if (Test-Path -LiteralPath $ico) { $sc.IconLocation = $ico + ',0' }; $sc.Description = 'Скачать и установить обновление UnityMesh VPN с GitHub'; $sc.Save()"

echo [6/6] Очистка временных файлов...
rmdir /s /q "%WORK_DIR%" >nul 2>&1

echo.
echo ==================================================
echo   ГОТОВО! UnityMesh VPN установлен, настроен и запущен.
echo   Ярлык добавлен на Рабочий стол и в меню Пуск.
echo   Временные файлы из AppData удалены.
echo ==================================================
if "%NO_PAUSE%"=="0" timeout /t 5 >nul
exit /b 0

:missing_token
echo [ОШИБКА] Не указан GitHub токен (GH_TOKEN) в начале этого .bat-файла!
echo Откройте %~nx0 в Блокноте и вставьте Fine-Grained Read-Only токен для %GH_REPO% в строку:
echo   set "GH_TOKEN=..."
echo.
if "%NO_PAUSE%"=="0" pause
exit /b 2

:download_fail
echo.
echo [ОШИБКА] Не удалось скачать архив с GitHub (%API_URL%).
echo Проверьте интернет и правильность GH_TOKEN (нужен доступ Contents: Read-only для %GH_REPO%).
rmdir /s /q "%WORK_DIR%" >nul 2>&1
if "%NO_PAUSE%"=="0" pause
exit /b 1

:extract_fail
echo.
echo [ОШИБКА] Не удалось распаковать архив или структура репозитория неполная.
rmdir /s /q "%WORK_DIR%" >nul 2>&1
if "%NO_PAUSE%"=="0" pause
exit /b 1

:uac_fail
echo.
echo [ОШИБКА] Не удалось установить службу (возможно, отклонено окно UAC).
rmdir /s /q "%WORK_DIR%" >nul 2>&1
if "%NO_PAUSE%"=="0" pause
exit /b 1

:user_fail
echo.
echo [ОШИБКА] Служба установлена, но не удалось создать ярлыки или запустить окно.
rmdir /s /q "%WORK_DIR%" >nul 2>&1
if "%NO_PAUSE%"=="0" pause
exit /b 1
