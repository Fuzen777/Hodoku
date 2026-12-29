@echo off
rem Builds Hodoku Dev as an optimized app in D:\Dev\Apps\Hodoku Dev and opens it. The daily Hodoku keeps running, untouched.
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\..\Publish-Portable.ps1" -Project "%~dp0.." -AppName "Hodoku" -Dev -Destination "%~1"
exit /b %errorlevel%
