# Read-only UI Automation smoke test for an already built debug binary.
param([Parameter(Mandatory=$true)][string]$Binary)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$desktops = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops').VirtualDesktopIDs
if ($desktops.Length -lt 32) { throw 'Desktop 2 is required' }
$root = Join-Path $env:LOCALAPPDATA ('Temp\opencode\xrs-uia-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $root | Out-Null
$process = $null
try {
    $exe = Join-Path $root 'xrs-uia-fixture.exe'
    Copy-Item -LiteralPath $Binary -Destination $exe
    $info = New-Object System.Diagnostics.ProcessStartInfo $exe
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    @($info.EnvironmentVariables.Keys) | Where-Object { $_ -like 'XRS_*' } |
        ForEach-Object { $info.EnvironmentVariables.Remove($_) }
    $info.EnvironmentVariables['RUST_LOG'] = 'info'
    $info.EnvironmentVariables['XRS_FIXTURES'] = '1'
    $info.EnvironmentVariables['XRS_DESKTOP'] = '2'
    $info.EnvironmentVariables['XRS_DATA_DIR'] = $root
    $info.EnvironmentVariables['XRS_WINDOW_SIZE'] = '1280x900'
    $info.EnvironmentVariables['XRS_ROUTE'] = 'home'
    $process = [System.Diagnostics.Process]::Start($info)
    $log = Join-Path $root 'logs\xrs.log'
    $ae = [System.Windows.Automation.AutomationElement]
    $controls = @{
        'Hyperlink' = @('X','Home','Explore','Notifications','Follow','Chat','Calls','Grok','History','Premium','Profile')
        'Button' = @('More','Account menu','Post','Add column','Add photos or video','Add a GIF','Add a poll',
                     'Grok','Add emoji','Schedule post','Tag a location','Tag a topic')
        'Tab' = @('Home timelines')
        'TabItem' = @('For you','Following')
        'Edit' = @(('What' + [char]0x2019 + 's happening?'))
        'Group' = @('Post composer','Post by X Engineering (@XEng)',('Post by Rust Weekly ' + [char]::ConvertFromUtf32(0x1f3b9) + ' (@rustweekly)'))
    }
    for ($i = 0; $i -lt 80; $i++) {
        Start-Sleep -Milliseconds 100
        $process.Refresh()
        if ($process.HasExited) { throw 'Fixture exited before exposing its window' }
        if (!(Test-Path -LiteralPath $log)) { continue }
        if (Select-String -Path $log -Pattern 'HTTP (403|429)' -Quiet) { throw 'Stopped on 403/429' }
        if ($process.MainWindowHandle -eq [IntPtr]::Zero) { continue }
        if (!(Select-String -Path $log -Pattern 'moved window to virtual desktop 2' -Quiet)) { continue }
        $window = $ae::FromHandle($process.MainWindowHandle)
        if ($window.Current.ProcessId -ne $process.Id) { throw 'Not the fixture window' }
        if ($window.Current.Name -notlike '*Home / X') { continue }
        $wanted = @{
            'xrs-navigation' = 'Main navigation'
            'xrs-main' = 'Main content'
            'xrs-discovery' = 'Discovery'
        }
        $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
        $child = $walker.GetFirstChild($window)
        while ($null -ne $child) {
            $id = $child.Current.AutomationId
            if ($id -and $wanted[$id] -eq $child.Current.Name) { $wanted.Remove($id) }
            $child = $walker.GetNextSibling($child)
        }
        if ($wanted.Count -ne 0) { continue }
        $missing = @(foreach ($role in $controls.Keys) {
            foreach ($name in $controls[$role]) {
                $filter = New-Object System.Windows.Automation.PropertyCondition $ae::NameProperty, $name
                $matches = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $filter)
                $matchingRole = @($matches | Where-Object { $_.Current.ControlType.ProgrammaticName -eq "ControlType.$role" })
                $count = if ($name -eq 'Post') { 2 } else { 1 }
                if ($matchingRole.Count -lt $count) { "$role/$name" }
            }
        })
        if ($missing.Count -eq 0) {
            Write-Output "UIA: $($window.Current.Name); landmarks, rail, Home tabs, composer, post articles"
            return
        }
    }
    if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 12 | Out-Host }
    throw "The Desktop 2 fixture did not expose all expected UIA controls: $($missing -join ', ')"
} finally {
    if ($process -and !$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    Remove-Item -LiteralPath $root -Recurse -Force
}
