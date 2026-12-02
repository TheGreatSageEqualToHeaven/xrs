# Rewrites scriptslibmpv.sha256 with the hash of the vendored runtime.
#
# Run this only after deliberately replacing vendormpvlibmpv-2.dll with a
# reviewed build: the pin is what keeps an unreviewed DLL out of a package.
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$dll = Join-Path $root 'vendor\mpv\libmpv-2.dll'
if (-not (Test-Path -LiteralPath $dll)) {
    throw ("missing $dll. Copy the reviewed Windows x64 libmpv-2.dll there first " +
        "(the file is gitignored).")
}

$hash = (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash.ToLowerInvariant()
$pin = Join-Path $root 'scripts\libmpv.sha256'
$lines = @(
    '# SHA-256 of the inline-video runtime vendor/mpv/libmpv-2.dll.',
    '# The DLL is gitignored, so this pin is how build.rs and scripts\package.ps1',
    '# know the copy is the reviewed build. scripts\pin-mpv.ps1 rewrites it after a',
    '# deliberate replacement; never edit the hash by hand to match an unknown file.',
    ('{0}  vendor/mpv/libmpv-2.dll' -f $hash)
)
# The file is ASCII only and keeps LF endings, so a re-pin leaves the tracked
# bytes alone when nothing else changed.
$text = ($lines -join [char]10) + [char]10
[System.IO.File]::WriteAllText($pin, $text, [System.Text.Encoding]::ASCII)
Write-Host "pinned libmpv-2.dll sha-256 $hash"
