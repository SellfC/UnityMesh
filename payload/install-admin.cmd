@echo off
chcp 65001 >nul
setlocal
set "UM_SCRIPT=%~dp0install-admin.ps1"
net session >nul 2>&1
if not "%ERRORLEVEL%"=="0" (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "try { $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File ' + [char]34 + $env:UM_SCRIPT + [char]34); exit $p.ExitCode } catch { Write-Host $_.Exception.Message; exit 1 }"
    set "EC=%ERRORLEVEL%"
    echo ExitCode=%EC%
    if not "%EC%"=="0" pause
    exit /b %EC%
)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%UM_SCRIPT%"
set "EC=%ERRORLEVEL%"
echo ExitCode=%EC%
if not "%EC%"=="0" pause
exit /b %EC%