# Assembles the release binaries into dist\xrs and zips them.
#
# scripts\package.cmd runs cargo first and then calls this script; run that, not
# this file, so the binaries are always fresh. Nothing here reads a secret: the
# package holds code only, and every runtime asset (icons, the app mark) is
# compiled into the executables with include_bytes!/include_str!.
[CmdletBinding()]
param(
    # Build a package without video support: skips the libmpv-2.dll requirement
    # (scripts\package.cmd --no-video).
    [switch]$NoVideo
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $root 'Cargo.toml'

$match = Select-String -LiteralPath $manifest -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $match) { throw "could not read the version from $manifest" }
$version = $match.Matches[0].Groups[1].Value

$targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$binaries = Join-Path $targetRoot 'release'
$dist = Join-Path $root 'dist'
$app = Join-Path $dist 'xrs'
$zip = Join-Path $dist ("xrs-{0}-windows-x64.zip" -f $version)

$executables = @('xrs.exe', 'xrs-login.exe')
foreach ($name in $executables) {
    $path = Join-Path $binaries $name
    if (-not (Test-Path -LiteralPath $path)) {
        throw "missing $path; run scripts\package.cmd so cargo builds the release profile first"
    }
}

if (Test-Path -LiteralPath $app) { Remove-Item -LiteralPath $app -Recurse -Force }
New-Item -ItemType Directory -Path $app -Force | Out-Null

foreach ($name in $executables) {
    Copy-Item -LiteralPath (Join-Path $binaries $name) -Destination $app
}

foreach ($name in @('README.md', 'LICENSE')) {
    $from = Join-Path $root $name
    if (Test-Path -LiteralPath $from) { Copy-Item -LiteralPath $from -Destination $app }
}

# Inline video needs libmpv-2.dll next to the executable. The DLL is gitignored,
# so a fresh clone does not have it: without the DLL this is a clear error unless
# the package is explicitly a no-video build.
$candidates = @(
    (Join-Path $root 'vendor\mpv\libmpv-2.dll'),
    (Join-Path $binaries 'libmpv-2.dll')
)
$mpv = $candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if ($mpv) {
    # The app loads the DLL into its own process, so a package takes only the
    # build scriptslibmpv.sha256 names. A missing pin or a different hash is an
    # error, not a warning: nothing ships a runtime nobody reviewed.
    $pinFile = Join-Path $root 'scripts\libmpv.sha256'
    $pinnedLine = if (Test-Path -LiteralPath $pinFile) {
        Get-Content -LiteralPath $pinFile |
            Where-Object { $_ -match '^\s*[0-9a-fA-F]{64}(\s|$)' } |
            Select-Object -First 1
    } else { $null }
    if (-not $pinnedLine) {
        throw ("scripts\libmpv.sha256 has no pinned sha-256, so libmpv-2.dll cannot be verified. " +
            "Pin the reviewed runtime with scripts\pin-mpv.ps1, or run scripts\package.cmd --no-video.")
    }
    $pinned = ($pinnedLine.Trim() -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -LiteralPath $mpv -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $pinned) {
        throw ("libmpv-2.dll at $mpv does not match scripts\libmpv.sha256: " +
            "pinned $pinned, found $actual. Replace the DLL with the pinned build, " +
            "or re-pin a reviewed replacement with scripts\pin-mpv.ps1.")
    }
    Copy-Item -LiteralPath $mpv -Destination $app
    Write-Host "bundled libmpv-2.dll from $mpv (sha-256 verified)"
}
elseif ($NoVideo) {
    Write-Host 'no-video package: libmpv-2.dll not bundled, video playback is disabled'
}
else {
    throw ("libmpv-2.dll is missing, so this package could not play video. " +
        "Copy the Windows x64 libmpv-2.dll to vendor\mpv\libmpv-2.dll (it is gitignored), " +
        "or run scripts\package.cmd --no-video for a package without video playback.")
}

if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
Compress-Archive -Path $app -DestinationPath $zip -CompressionLevel Optimal

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($entry in $archive.Entries) {
        Write-Host ("  {0,10}  {1}" -f $entry.Length, $entry.FullName)
    }
}
finally {
    $archive.Dispose()
}

Write-Host "wrote $zip"
