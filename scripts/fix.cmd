@echo off
rem Auto-fix what can be fixed mechanically, then run the gate.
setlocal
set TC=+stable-x86_64-pc-windows-msvc
cargo %TC% fmt --all
cargo %TC% clippy --all-targets --fix --allow-dirty --allow-staged --message-format short
cargo %TC% fmt --all
call %~dp0check.cmd
