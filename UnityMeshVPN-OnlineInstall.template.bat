@echo off
chcp 65001 >nul
setlocal
title Установка / Обновление UnityMesh VPN

set "GH_REPO=SellfC/UnityMesh"
set "GH_BRANCH=main"
set "GH_TOKEN=PASTE_YOUR_READONLY_GITHUB_TOKEN_HERE"

set "NO_PAUSE=0"
set "FORCE_UPDATE=0"
if /i "%~1"=="--no-pause" set "NO_PAUSE=1"
if /i "%~2"=="--no-pause" set "NO_PAUSE=1"
if /i "%~1"=="--force" set "FORCE_UPDATE=1"
if /i "%~2"=="--force" set "FORCE_UPDATE=1"

set "WORK_DIR=%LOCALAPPDATA%\UnityMeshVPN-Setup"
set "ZIP_FILE=%WORK_DIR%\repo.zip"
set "SRC_DIR=%WORK_DIR%\src"
set "UPDATER_DIR=%LOCALAPPDATA%\UnityMeshVPN-Updater"
set "UPDATER_BAT=%UPDATER_DIR%\Update-UnityMeshVPN.bat"
set "LOCAL_VER_FILE=C:\Users\Public\Documents\UnityMeshVPN\version.txt"

echo ==================================================
echo   UnityMesh VPN — Онлайн-установка и обновление
echo ==================================================
echo.

if "%GH_TOKEN%"=="" goto :missing_token
if "%GH_TOKEN%"=="PASTE_YOUR_READONLY_GITHUB_TOKEN_HERE" goto :missing_token

if "%FORCE_UPDATE%"=="0" if exist "%LOCAL_VER_FILE%" (
    echo [0/6] Проверка установленной версии...
    powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='SilentlyContinue'; $lvRaw = (Get-Content -LiteralPath $env:LOCAL_VER_FILE -Raw -Encoding UTF8).Trim().TrimStart('v','V'); if ($lvRaw -match '^\d+\.\d+$') { $lvRaw += '.0' }; $url = ('https://api.github.com/repos/{0}/contents/payload/version.txt?ref={1}' -f $env:GH_REPO, $env:GH_BRANCH); $pxUp = $false; try { $t = New-Object System.Net.Sockets.TcpClient; $ar = $t.BeginConnect('127.0.0.1', 10813, $null, $null); if ($ar.AsyncWaitHandle.WaitOne(150, $false)) { $t.EndConnect($ar); $pxUp = $true }; $t.Close() } catch {}; $routes = if ($pxUp) { @(@('-x','http://127.0.0.1:10813'), @()) } else { @(@()) }; $rvRaw = ''; foreach ($px in $routes) { $cargs = @('-fsSL','--retry','1','--connect-timeout','8','--max-time','12') + $px + @('-H','Accept: application/vnd.github.raw+json','-H',('Authorization: Bearer ' + $env:GH_TOKEN),'-H','User-Agent: UnityMeshVPN-Installer','-H','Cache-Control: no-cache',$url); $out = & curl.exe @cargs 2>$null; if ($LASTEXITCODE -eq 0 -and $out) { $rvRaw = ((@($out) -join '').Trim().TrimStart('v','V')); break } }; if ($rvRaw -match '^\d+\.\d+$') { $rvRaw += '.0' }; [version]$lv = $null; [version]$rv = $null; if ([version]::TryParse($lvRaw, [ref]$lv) -and [version]::TryParse($rvRaw, [ref]$rv)) { if ($lv -ge $rv) { Write-Host ('У вас уже установлена актуальная версия UnityMesh VPN (v' + $lv + '). Обновление не требуется (для переустановки: --force).'); exit 10 } else { Write-Host ('Найдена новая версия: v' + $rv + ' (текущая: v' + $lv + ').') } }"
    if "%ERRORLEVEL%"=="10" (
        if "%NO_PAUSE%"=="0" timeout /t 4 >nul
        exit /b 0
    )
)

echo [1/6] Скачивание актуальной версии с GitHub (%GH_REPO%)...
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "if (Test-Path -LiteralPath $env:WORK_DIR) { Remove-Item -LiteralPath $env:WORK_DIR -Recurse -Force -ErrorAction SilentlyContinue }; New-Item -ItemType Directory -Force -Path $env:WORK_DIR, $env:SRC_DIR | Out-Null"

set "API_URL=https://api.github.com/repos/%GH_REPO%/zipball/%GH_BRANCH%"
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "try { $t = New-Object System.Net.Sockets.TcpClient; $ar = $t.BeginConnect('127.0.0.1', 10813, $null, $null); $ok = $ar.AsyncWaitHandle.WaitOne(150, $false); if ($ok) { $t.EndConnect($ar); $t.Close(); exit 0 }; $t.Close() } catch {}; exit 1" >nul 2>&1
if not errorlevel 1 (
    echo Маршрут загрузки: через VPN-прокси 127.0.0.1:10813
    curl.exe -fL --retry 1 --connect-timeout 15 --speed-limit 65536 --speed-time 15 -x http://127.0.0.1:10813 -H "Accept: application/vnd.github+json" -H "Authorization: Bearer %GH_TOKEN%" -H "User-Agent: UnityMeshVPN-Installer" "%API_URL%" -o "%ZIP_FILE%"
    if errorlevel 1 (
        echo Загрузка через прокси не удалась, пробую напрямую...
        if exist "%ZIP_FILE%" del /f /q "%ZIP_FILE%" >nul 2>&1
        curl.exe -fL --retry 2 --connect-timeout 15 -H "Accept: application/vnd.github+json" -H "Authorization: Bearer %GH_TOKEN%" -H "User-Agent: UnityMeshVPN-Installer" "%API_URL%" -o "%ZIP_FILE%"
        if errorlevel 1 goto :download_fail
    )
) else (
    curl.exe -fL --retry 2 --connect-timeout 15 -H "Accept: application/vnd.github+json" -H "Authorization: Bearer %GH_TOKEN%" -H "User-Agent: UnityMeshVPN-Installer" "%API_URL%" -o "%ZIP_FILE%"
    if errorlevel 1 (
        echo Прямое скачивание не удалось, пробую через локальный прокси 127.0.0.1:10813...
        if exist "%ZIP_FILE%" del /f /q "%ZIP_FILE%" >nul 2>&1
        curl.exe -fL --retry 2 --connect-timeout 15 -x http://127.0.0.1:10813 -H "Accept: application/vnd.github+json" -H "Authorization: Bearer %GH_TOKEN%" -H "User-Agent: UnityMeshVPN-Installer" "%API_URL%" -o "%ZIP_FILE%"
        if errorlevel 1 goto :download_fail
    )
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
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-Item -ItemType Directory -Force -Path $env:UPDATER_DIR | Out-Null; $src = $env:SELF_BAT; $dst = $env:UPDATER_BAT; if ($src -ine $dst) { Copy-Item -LiteralPath $src -Destination $dst -Force }; $wsh = New-Object -ComObject WScript.Shell; $lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Обновить UnityMesh VPN.lnk'; $sc = $wsh.CreateShortcut($lnk); $ps1 = 'C:\Users\Public\Documents\UnityMeshVPN\update-from-github.ps1'; if (Test-Path -LiteralPath $ps1) { $sc.TargetPath = 'powershell.exe'; $sc.Arguments = ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $ps1 + [char]34); $sc.WorkingDirectory = 'C:\Users\Public\Documents\UnityMeshVPN' } else { $sc.TargetPath = $dst; $sc.WorkingDirectory = $env:UPDATER_DIR }; $ico = 'C:\Users\Public\Documents\UnityMeshVPN\app.ico'; if (Test-Path -LiteralPath $ico) { $sc.IconLocation = $ico + ',0' }; $sc.Description = 'Проверить и установить обновление UnityMesh VPN с GitHub'; $sc.Save()"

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
