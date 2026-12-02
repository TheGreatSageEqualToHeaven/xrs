# Installs a packaged xrs for the current user, no administrator rights needed.
#
#   scripts\package.cmd
#   powershell -ExecutionPolicy Bypass -File scripts\install.ps1
#
# The files land in %LOCALAPPDATA%\Programs\xrs and a Start Menu shortcut points
# at xrs.exe; nothing is written outside the user's profile. Only a copy run
# from this folder writes the per-user shell registrations (the xrs: and
# xrs-toast: protocols and the AppUserModelId key), and uninstall.ps1 removes
# them again.
[CmdletBinding()]
param(
    # Directory holding the packaged binaries; defaults to dist\xrs.
    [string]$Source,
    # Skip the Start Menu shortcut.
    [switch]$NoShortcut
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if (-not $Source) { $Source = Join-Path $root 'dist\xrs' }

$sourceExe = Join-Path $Source 'xrs.exe'
if (-not (Test-Path -LiteralPath $sourceExe)) {
    throw "no xrs.exe in $Source; run scripts\package.cmd first"
}

$running = Get-Process -Name 'xrs' -ErrorAction SilentlyContinue
if ($running) { throw 'xrs is running; close it before installing over it' }

$programs = Join-Path $env:LOCALAPPDATA 'Programs\xrs'
if (Test-Path -LiteralPath $programs) {
    Remove-Item -LiteralPath $programs -Recurse -Force
}
New-Item -ItemType Directory -Path $programs -Force | Out-Null
Copy-Item -Path (Join-Path $Source '*') -Destination $programs -Recurse -Force

if (-not $NoShortcut) {
    $startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    New-Item -ItemType Directory -Path $startMenu -Force | Out-Null
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut((Join-Path $startMenu 'xrs.lnk'))
    $shortcut.TargetPath = Join-Path $programs 'xrs.exe'
    $shortcut.WorkingDirectory = $programs
    $shortcut.IconLocation = (Join-Path $programs 'xrs.exe') + ',0'
    $shortcut.Description = 'xrs - a native X client'
    $shortcut.Save()
    Write-Host "shortcut: $(Join-Path $startMenu 'xrs.lnk')"
}

Write-Host "installed to $programs"
Write-Host 'settings, the sign-in and the logs stay in %LOCALAPPDATA%\xrs'
