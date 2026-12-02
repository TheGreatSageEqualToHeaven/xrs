@echo off
rem Builds the release binaries and assembles dist\xrs plus a zip of it.
rem Usage: scripts\package.cmd [--no-video]   (set CARGO_TARGET_DIR first to reuse a target dir)
rem   --no-video  skip the libmpv-2.dll requirement and ship without video playback
setlocal
set TC=+stable-x86_64-pc-windows-msvc
if not defined CARGO_TARGET_DIR set CARGO_TARGET_DIR=%~dp0..\target
cargo %TC% build --release --bins || goto :fail
set PKG_ARGS=
if /i "%~1"=="--no-video" set PKG_ARGS=-NoVideo
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0package.ps1" %PKG_ARGS% || goto :fail
echo package: OK
exit /b 0
:fail
echo package: FAILED
exit /b 1
