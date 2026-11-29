@echo off
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install-admin.ps1"
set EC=%ERRORLEVEL%
echo ExitCode=%EC%
if not "%EC%"=="0" pause
exit /b %EC%
