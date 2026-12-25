@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0TopUp-TestGround.ps1" %*
exit /b %errorlevel%
