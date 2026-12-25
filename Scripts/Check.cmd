@echo off
setlocal
pushd "%~dp0..\hodoku"
cargo fmt --all --check || goto :fail
cargo clippy --workspace --all-targets -- -D warnings || goto :fail
cargo test --workspace || goto :fail
call npm run check || goto :fail
popd
exit /b 0
:fail
set ERR=%ERRORLEVEL%
popd
exit /b %ERR%
