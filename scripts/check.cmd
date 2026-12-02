@echo off
rem Quality gate: formatting, lints (warnings are errors), tests. Run before every commit.
setlocal
set TC=+stable-x86_64-pc-windows-msvc
cargo %TC% fmt --all -- --check || goto :fail
cargo %TC% clippy --all-targets --message-format short -- -D warnings || goto :fail
cargo %TC% test --all-targets --message-format short || goto :fail
echo check: OK
exit /b 0
:fail
echo check: FAILED
exit /b 1
