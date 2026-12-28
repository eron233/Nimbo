#Requires -Version 7.0
# Proves the AppContainer sandbox of the packaged browser on a real Windows desktop.
#   -Attacks:    a process started exactly like the browser tries to read and write the user's
#                files, open the broker, reach this computer and the local network, start a
#                program and read the user's environment (all must fail), and to reach the
#                internet (must work). See src/sandbox.rs.
#   -PublicSite: the sandboxed browser opens a public site, its window shows the page title,
#                and it ends together with the broker.
#   -CloseNormally: the same page, then the window is closed as a user would; the browser and
#                the broker must both exit cleanly.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke",
    [switch]$Attacks,
    [switch]$PublicSite,
    [switch]$CloseNormally,
    [int]$TimeoutSeconds = 120
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'The sandbox smoke requires Windows.' }
if (-not ($Attacks -or $PublicSite -or $CloseNormally)) { throw 'Choose -Attacks, -PublicSite or -CloseNormally.' }
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running.' }
# The other QA steps run the unsandboxed laboratory; this one must not.
Remove-Item Env:NIMBO_SEM_ISOLAMENTO -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Evidence | Out-Null
$Evidence = (Resolve-Path $Evidence).Path
$exe = (Resolve-Path "$Package/nimbo.exe").Path

if ($Attacks) {
    $report = Join-Path $Evidence 'sandbox-attacks.txt'
    Remove-Item -LiteralPath $report -ErrorAction SilentlyContinue
    $broker = Start-Process -FilePath $exe -ArgumentList @('--testar-isolamento', "`"$report`"") -PassThru
    if (-not $broker.WaitForExit($TimeoutSeconds * 1000)) {
        Stop-Process -Id $broker.Id -Force
        throw 'The sandbox self-test did not finish in time.'
    }
    if (-not (Test-Path -LiteralPath $report)) { throw "The sandbox self-test wrote no report (exit $($broker.ExitCode))." }
    Get-Content -LiteralPath $report | ForEach-Object { Write-Host $_ }
    if ($broker.ExitCode -ne 0) { throw "The sandbox self-test failed (exit $($broker.ExitCode))." }
}

if ($PublicSite) {
    $profileDir = Join-Path ([IO.Path]::GetTempPath()) "nimbo-sandbox-profile-$PID"
    $env:NIMBO_PROFILE = $profileDir
    $broker = Start-Process -FilePath $exe -ArgumentList @('https://example.com/') -PassThru
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $window = $null
    try {
        while ((Get-Date) -lt $deadline) {
            $window = Get-Process nimbo -ErrorAction SilentlyContinue |
                Where-Object { $_.MainWindowTitle -like '*Example Domain*' } | Select-Object -First 1
            if ($window) { break }
            if ($broker.HasExited) { throw "The broker ended before the page appeared (exit $($broker.ExitCode))." }
            Start-Sleep -Milliseconds 500
        }
        $titles = @(Get-Process nimbo -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id): '$($_.MainWindowTitle)'" })
        $titles | Set-Content -LiteralPath (Join-Path $Evidence 'sandbox-public-site.txt') -Encoding utf8
        $titles | ForEach-Object { Write-Host $_ }
        if (-not $window) {
            # Where the browser may have left its reason: its own Temp, the container's
            # Temp (Windows gives AppContainer processes their own), and the broker's.
            $candidates = @(
                (Join-Path $profileDir 'Temp/nimbo-erro.txt'),
                (Join-Path ([IO.Path]::GetTempPath()) 'nimbo-erro.txt')
            ) + @(Get-ChildItem -Path (Join-Path $env:LOCALAPPDATA 'Packages') -Filter 'nimbo-erro.txt' -Recurse -ErrorAction SilentlyContinue | ForEach-Object FullName)
            foreach ($file in $candidates) {
                if (Test-Path -LiteralPath $file) { Write-Host "Nimbo reported ($file): $(Get-Content -LiteralPath $file -Raw)" }
            }
            # The text of any window the browser or broker shows, such as an error dialog.
            Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
            foreach ($process in @(Get-Process nimbo -ErrorAction SilentlyContinue)) {
                if ($process.MainWindowHandle -eq [IntPtr]::Zero) { continue }
                $root = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
                $names = $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                    ForEach-Object { $_.Current.Name } | Where-Object { $_ }
                Write-Host "Window of $($process.Id) ($($process.MainWindowTitle)): $($names -join ' | ')"
            }
            if ($broker.HasExited) { Write-Host "Broker exit code: $($broker.ExitCode)" }
            throw 'The public page title never appeared in a Nimbo window.'
        }
        if ($window.Id -eq $broker.Id) { throw 'The page was drawn by the broker, not by the sandboxed browser.' }
    } finally {
        # Closing the broker closes its job, which must end the sandboxed browser too.
        if (-not $broker.HasExited) { Stop-Process -Id $broker.Id -Force }
    }
    $gone = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $gone -and (Get-Process nimbo -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 250 }
    if (Get-Process nimbo -ErrorAction SilentlyContinue) {
        Get-Process nimbo | Stop-Process -Force
        throw 'The sandboxed browser outlived its broker.'
    }
    Remove-Item -LiteralPath $profileDir -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host 'Public site opened in the sandboxed browser.'
}

if ($CloseNormally) {
    $profileDir = Join-Path ([IO.Path]::GetTempPath()) "nimbo-sandbox-close-$PID"
    $env:NIMBO_PROFILE = $profileDir
    $broker = Start-Process -FilePath $exe -ArgumentList @('https://example.com/') -PassThru
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $window = $null
    try {
        while ((Get-Date) -lt $deadline -and -not $window) {
            $window = Get-Process nimbo -ErrorAction SilentlyContinue |
                Where-Object { $_.Id -ne $broker.Id -and $_.MainWindowTitle -like '*Example Domain*' } | Select-Object -First 1
            if ($broker.HasExited) { throw "The broker ended before the page appeared (exit $($broker.ExitCode))." }
            if (-not $window) { Start-Sleep -Milliseconds 500 }
        }
        if (-not $window) { throw 'The public page title never appeared in the sandboxed window.' }
        Start-Sleep -Seconds 2
        if (-not $window.CloseMainWindow()) { throw 'The sandboxed window did not take the close request.' }
        $browserExited = $window.WaitForExit(20000)
        $brokerExited = $broker.WaitForExit(10000)
        Write-Host "Browser exited: $browserExited$(if ($browserExited) { " (code $($window.ExitCode))" })"
        Write-Host "Broker exited: $brokerExited$(if ($brokerExited) { " (code $($broker.ExitCode))" })"
        foreach ($file in @(Get-ChildItem -Path (Join-Path $env:LOCALAPPDATA 'Packages') -Filter 'nimbo-erro.txt' -Recurse -ErrorAction SilentlyContinue | ForEach-Object FullName)) {
            Write-Host "Nimbo reported ($file): $(Get-Content -LiteralPath $file -Raw)"
        }
        if (-not $browserExited) {
            # Where the browser waits: thread stacks from the Windows debugger, without attaching.
            $window.Refresh()
            Write-Host "Browser window after close: '$($window.MainWindowTitle)' threads=$($window.Threads.Count)"
            $cdb = @(Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\Debuggers\x64\cdb.exe", "$env:ProgramFiles\Windows Kits\10\Debuggers\x64\cdb.exe" -ErrorAction SilentlyContinue | Select-Object -First 1)
            if ($cdb) {
                $symbols = (Resolve-Path "$PSScriptRoot/../target/release" -ErrorAction SilentlyContinue).Path
                & $cdb[0].FullName -pv -p $window.Id -y "$symbols" -c '.symopt+0x40; ~*kc 25; qd' 2>&1 |
                    Where-Object { $_ -match '^\s*(#|\d|\.|nimbo|servo|ntdll|KERNEL|win32u|USER32|combase|ucrt)' } |
                    Select-Object -First 400 | ForEach-Object { Write-Host $_ }
            } else { Write-Host 'No cdb.exe on this machine.' }
            throw 'The sandboxed browser did not exit after its window was closed.'
        }
        if ($window.ExitCode -ne 0) { throw "The sandboxed browser exited with code $($window.ExitCode)." }
        if (-not $brokerExited) { throw 'The broker outlived the browser it started.' }
        if ($broker.ExitCode -ne 0) { throw "The broker exited with code $($broker.ExitCode)." }
    } finally {
        if (-not $broker.HasExited) { Stop-Process -Id $broker.Id -Force }
        Get-Process nimbo -ErrorAction SilentlyContinue | Stop-Process -Force
        Remove-Item -LiteralPath $profileDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host 'The sandboxed browser and its broker closed cleanly.'
}
