# Removes what scripts\install.ps1 put in place for the current user.
#
#   powershell -ExecutionPolicy Bypass -File scripts\uninstall.ps1
#
# It also removes the per-user shell registrations xrs writes for itself once
# it runs from that folder: the xrs: and xrs-toast: protocols and the
# AppUserModelId key its notifications use.
#
# Settings, the stored sign-in and the logs live in %LOCALAPPDATA%\xrs and are
# kept: signing in again after a reinstall then works without a browser round
# trip. Pass -PurgeData to delete that directory too.
[CmdletBinding()]
param(
    # Also delete %LOCALAPPDATA%\xrs (settings, session fallback, WebView2 profile, logs).
    [switch]$PurgeData
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$running = Get-Process -Name 'xrs' -ErrorAction SilentlyContinue
if ($running) { throw 'xrs is running; close it before uninstalling' }

$programs = Join-Path $env:LOCALAPPDATA 'Programs\xrs'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\xrs.lnk'
# The keys the app writes from the installed location (see src/protocol.rs and
# win32::register_app_user_model_id); nothing outside these is touched.
$registrations = @(
    'HKCU:\Software\Classes\xrs',
    'HKCU:\Software\Classes\xrs-toast',
    'HKCU:\Software\Classes\AppUserModelId\xrs.desktop'
)

foreach ($key in $registrations) {
    if (Test-Path -LiteralPath $key) {
        Remove-Item -LiteralPath $key -Recurse -Force
        Write-Host "removed $key"
    }
}

if (Test-Path -LiteralPath $shortcut) {
    Remove-Item -LiteralPath $shortcut -Force
    Write-Host "removed $shortcut"
}
if (Test-Path -LiteralPath $programs) {
    Remove-Item -LiteralPath $programs -Recurse -Force
    Write-Host "removed $programs"
}
else {
    Write-Host "nothing installed in $programs"
}

if ($PurgeData) {
    $data = Join-Path $env:LOCALAPPDATA 'xrs'
    if (Test-Path -LiteralPath $data) {
        Remove-Item -LiteralPath $data -Recurse -Force
        Write-Host "removed $data"
    }
    # The credential itself is a Windows Credential Manager entry that only the
    # app's own sign-out clears; cmdkey is the system tool for the rest.
    Write-Host 'note: run "cmdkey /delete:xrs" to drop the stored sign-in from Credential Manager'
}
else {
    Write-Host 'kept %LOCALAPPDATA%\xrs; pass -PurgeData to delete it'
}
