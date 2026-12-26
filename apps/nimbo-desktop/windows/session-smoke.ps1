#Requires -Version 7.0
# Real Windows window: visit three tabs, close/reopen, recover saved active tab, check a
# private session does not touch the supplied profile. Everything is synthetic/local.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/session",
    [ValidateRange(10,180)][int]$TimeoutSeconds = 45,
    [string]$LaunchDirectory = '',
    [switch]$VerifyAngle,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running; no QA input will be sent.' }
$exe = (Resolve-Path "$Package/nimbo.exe").Path
$Evidence = New-QaEvidence $Evidence
"Evidence: $Evidence"
$scratch = New-QaScratch
$profile = Join-Path $scratch 'profile'
$privateProfile = Join-Path $scratch 'private-profile'
$run = $null
$fixture = $null
$pages = @()
$result = [ordered]@{
    schema = 1; status = 'running'; platform = 'Windows x64'; started_utc = [DateTime]::UtcNow.ToString('o')
    binary_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
    checks = [Collections.Generic.List[object]]::new()
}
# Failure-only metadata from the synthetic root process; there is no
# foreground activation, input, screenshot or inspection of unrelated HWNDs.
function Initialize-SessionDiagnostic {
if (-not ('NimboSessionQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
namespace NimboSessionQa {
    public static class Native {
        delegate bool WindowProc(IntPtr hwnd, IntPtr state);
        [DllImport("user32.dll")] static extern bool EnumWindows(WindowProc proc, IntPtr state);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
        [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr hwnd);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder text,int n);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowTextLength(IntPtr hwnd);
        public static string[] Inspect(uint expectedPid) {
            var windows=new List<string>();
            EnumWindows((h,_)=>{
                uint actual;GetWindowThreadProcessId(h,out actual);
                if (actual!=expectedPid) return true;
                if (windows.Count>=16) { windows.Add("owned_window_limit");return false; }
                var cls=new StringBuilder(128);GetClassName(h,cls,cls.Capacity);
                // Metadata only; do not read the window title's contents.
                windows.Add("class="+cls+" visible="+IsWindowVisible(h)+" enabled="+IsWindowEnabled(h)+" title_present="+(GetWindowTextLength(h)>0));
                return true;
            },IntPtr.Zero);
            return windows.ToArray();
        }
    }
}
'@
}
}
function Get-SessionFailureMetadata($Run,$Fixture,$Pages,[string]$Exe,[string]$Profile) {
    $record=[ordered]@{stage='failure-before-cleanup';fixture_requests=@();root_start_matches=$false}
    if ($Fixture) {
        try { $record.fixture_requests=@(foreach ($page in $Pages) { [pscustomobject]@{index=$page.index;requests=$Fixture.Count($page.route)} }) }
        catch { $record.fixture_diagnostic_error=$_.Exception.GetType().Name }
    }
    $record.profile_directory_exists=(Test-Path -LiteralPath $Profile -PathType Container)
    $record.session_file_exists=(Test-Path -LiteralPath (Join-Path $Profile 'session.json') -PathType Leaf)
    if (-not $Run) { return [pscustomobject]$record }
    try {
        $Run.Root.Refresh()
        $record.root_exited=$Run.Root.HasExited
        if ($record.root_exited) { $record.exit_code=$Run.Root.ExitCode;return [pscustomobject]$record }
        $record.root_start_matches=($Run.Root.StartTime.ToUniversalTime().Ticks -eq $Run.RootStart)
        if (-not $record.root_start_matches) { return [pscustomobject]$record }
        $record.main_window_present=($Run.Root.MainWindowHandle -ne [IntPtr]::Zero)
        $record.main_title_present=(-not [string]::IsNullOrEmpty($Run.Root.MainWindowTitle))
        Initialize-SessionDiagnostic
        $record.owned_windows=@([NimboSessionQa.Native]::Inspect($Run.Root.Id))
        $record.tree=Get-QaProcessTree $Run
    } catch { $record.process_diagnostic_error=$_.Exception.GetType().Name }
    if ($record.root_start_matches -eq $true) {
        try {
            $packageRoot=Split-Path -Parent $Exe
            $record.angle=@($Run.Root.Modules | Where-Object { $_.ModuleName -in 'libEGL.dll','libGLESv2.dll' } | ForEach-Object {
                [pscustomobject]@{name=$_.ModuleName;from_package=[string]::Equals($_.FileName,(Join-Path $packageRoot $_.ModuleName),[StringComparison]::OrdinalIgnoreCase)}
            })
        } catch { $record.angle_diagnostic_error=$_.Exception.GetType().Name }
    }
    return [pscustomobject]$record
}

function Check-Page([string]$Name, $Page) {
    $ready = Wait-QaPage $run @($Page) $TimeoutSeconds (Join-Path $Evidence "$Name.png")
    $requests = $fixture.Count($Page.route)
    if ($requests -lt 1) { throw "Visible page $($Page.index) never requested from fixture." }
    $result.checks.Add([pscustomobject]@{name=$Name; status='pass'; page=$ready.index; colour_share=$ready.colour_share; observed_ms=$ready.elapsed_ms; fixture_requests=$requests})
    "ok: $Name (tab $($ready.index), visible colour $([Math]::Round($ready.colour_share,3)))"
}
function Check-Session([string]$Name,[int]$Count,[int]$Active) {
    $path = Join-Path $profile 'session.json'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (Test-Path -LiteralPath $path) {
            try {
                $saved = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json
                $valid = @($saved.tabs).Count -eq $Count -and $saved.active -eq $Active
                if ($valid) {
                    for ($i=0; $i -lt $Count; $i++) {
                        if ($saved.tabs[$i].address -ne $pages[$i].url) { $valid = $false; break }
                    }
                }
                if ($valid) {
                    $result.checks.Add([pscustomobject]@{name=$Name;status='pass';tab_count=$Count;active_index=$Active})
                    "ok: $Name ($Count persisted tabs, active index $Active)"
                    return
                }
            } catch [System.Management.Automation.RuntimeException] {
                # A file being replaced can be briefly unavailable. Retry boundedly;
                # a permanent parse or I/O failure still fails the check.
            }
        }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw "Could not prove ${Name}: expected $Count tabs, active index $Active, original order."
}
try {
    $fixture = New-QaHttpFixture
    $pages = @(New-QaPages $scratch 3 -Fixture $fixture)
    $urls = @($pages | ForEach-Object { $_.url })
    $run = Start-QaProcess $exe (@('--profile',$profile) + $urls) $profile $LaunchDirectory
    $null = Wait-QaPage $run $pages $TimeoutSeconds (Join-Path $Evidence 'first-visible.png')
    if ($VerifyAngle) {
        # This app uses ANGLE on Windows. Confirm the actual loaded images, not
        # merely that copies of the expected DLLs exist beside the executable.
        $packageRoot = Split-Path -Parent $exe
        $run.Root.Refresh()
        $modules = @($run.Root.Modules | Where-Object { $_.ModuleName -in 'libEGL.dll','libGLESv2.dll' })
        foreach ($name in 'libEGL.dll','libGLESv2.dll') {
            $matching = @($modules | Where-Object { $_.ModuleName -ieq $name })
            if ($matching.Count -ne 1 -or -not [string]::Equals($matching[0].FileName, (Join-Path $packageRoot $name), [StringComparison]::OrdinalIgnoreCase)) {
                throw "The running Nimbo did not load its own packaged $name."
            }
        }
        $result.checks.Add([pscustomobject]@{name='loaded-packaged-angle';status='pass';modules=@($modules | ForEach-Object { [pscustomobject]@{name=$_.ModuleName;sha256=(Get-FileHash -LiteralPath $_.FileName -Algorithm SHA256).Hash} })})
    }
    foreach ($index in 0..2) {
        Send-QaShortcut $run ('^' + ($index+1))
        Check-Page "initial-tab-$($index+1)" $pages[$index]
    }
    # Third tab active. A close must show the second; reopen must show the third,
    # with actual JS-generated title and painted pixels, not merely an entry in tab state.
    Send-QaShortcut $run '^w'
    Check-Page 'close-third' $pages[1]
    Check-Session 'closed-tab-removed' 2 1
    Send-QaShortcut $run '^+t'
    Check-Page 'reopen-third' $pages[2]
    Check-Session 'reopened-tab-restored' 3 2

    # The typed token uniquely matches a local visited URL but is not itself a URL.
    # Raw Enter would search the web (blocked), so only a selected suggestion can
    # retrieve the matching fixture. Keep the existing three-tab session intact.
    $token = [regex]::Match($pages[0].route, '[a-f0-9]{32}').Value
    if ($token.Length -ne 32) { throw 'Missing synthetic suggestion token.' }
    $beforeSuggestion = $fixture.Count($pages[0].route)
    Send-QaShortcut $run '^t'
    Start-Sleep -Milliseconds 250
    Send-QaShortcut $run '^l'
    Start-Sleep -Milliseconds 250
    Send-QaShortcut $run $token
    Start-Sleep -Milliseconds 250
    Send-QaShortcut $run '{DOWN}'
    Start-Sleep -Milliseconds 250
    Send-QaShortcut $run '{ENTER}'
    Check-Page 'keyboard-history-suggestion' $pages[0]
    if ($fixture.Count($pages[0].route) -le $beforeSuggestion) {
        throw 'Keyboard selection did not retrieve the matching local history URL.'
    }
    Send-QaShortcut $run '^w'
    Check-Page 'close-suggestion-tab' $pages[2]
    Check-Session 'suggestion-left-original-session' 3 2
    Send-QaShortcut $run '^2'
    Check-Page 'select-second' $pages[1]
    try { Close-QaProcess $run -RequireCleanExit } finally { $run = $null }
    Check-Session 'persisted-tabs-and-selection' 3 1
    $result.initial_fixture_counts = @(Get-QaFixtureCounts $fixture $pages -RequireVisited)

    # Fresh process, same synthetic profile, no CLI addresses supplied.
    $run = Start-QaProcess $exe @('--profile',$profile) $profile $LaunchDirectory
    Check-Page 'restored-active-second' $pages[1]
    Send-QaShortcut $run '^1'
    Check-Page 'restored-first' $pages[0]
    Send-QaShortcut $run '^3'
    Check-Page 'restored-third' $pages[2]
    try { Close-QaProcess $run -RequireCleanExit } finally { $run = $null }

    $result.restored_fixture_counts = @(Get-QaFixtureCounts $fixture $pages -RequireVisited)
    foreach ($page in $pages) {
        if ($fixture.Count($page.route) -le $result.initial_fixture_counts[$page.index-1].requests) {
            throw "Restored tab $($page.index) was not retrieved again from the live fixture."
        }
    }
    $before = (Get-FileHash -LiteralPath (Join-Path $profile 'session.json') -Algorithm SHA256).Hash
    $run = Start-QaProcess $exe @('--private','--profile',$privateProfile,$pages[0].url) $privateProfile $LaunchDirectory
    Check-Page 'private-tab' $pages[0]
    if ($run.Root.MainWindowTitle -notlike '*Nimbo (privado)*') { throw 'Private window is not identified as such.' }
    try { Close-QaProcess $run -RequireCleanExit } finally { $run = $null }
    if (Test-Path -LiteralPath $privateProfile) { throw 'Private browsing created the supplied profile folder.' }
    if ((Get-FileHash -LiteralPath (Join-Path $profile 'session.json') -Algorithm SHA256).Hash -ne $before) {
        throw 'Private browsing mutated the normal profile session.'
    }
    if ($fixture.Count($pages[0].route) -le $result.restored_fixture_counts[0].requests) {
        throw 'Private tab did not retrieve the local fixture.'
    }
    $result.final_fixture_counts = @(Get-QaFixtureCounts $fixture $pages -RequireVisited)
    $result.checks.Add([pscustomobject]@{name='private-profile-not-written';status='pass'})
    'ok: private window did not touch either synthetic profile'
    $result.status = 'pass'
} catch {
    $result.status = 'fail'
    $result.error = $_.Exception.Message
    try { $result.failure_metadata=Get-SessionFailureMetadata $run $fixture $pages $exe $profile }
    catch { $result.diagnostic_error=$_.Exception.GetType().Name }
    throw
} finally {
    try { if ($run) { Close-QaProcess $run } } finally { try {
        if ($fixture) { $fixture.Dispose() }
    } catch {
        $result.status='fail'
        $result.error=$_.Exception.Message
        throw
    } finally {
        $result.finished_utc = [DateTime]::UtcNow.ToString('o')
        $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Evidence 'session-results.json') -Encoding utf8
        Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    } }
}
