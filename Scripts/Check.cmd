@echo off
rem Passed or not, it deletes old builds of our own crates from the build folder it used after the checks
rem (Prune-Build.ps1), which would otherwise grow by gigabytes a day. Its exit code stays the checks'.
setlocal
pushd "%~dp0..\hodoku"
call :checks
set "RESULT=%ERRORLEVEL%"
popd
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Prune-Build.ps1"
exit /b %RESULT%

:checks
cargo fmt --all --check || exit /b 1
cargo clippy --workspace --all-targets -- -D warnings || exit /b 1
cargo test --workspace || exit /b 1
call npm run check || exit /b 1
exit /b 0