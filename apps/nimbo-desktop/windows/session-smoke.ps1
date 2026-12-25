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
$result = [ordered]@{
    schema = 1; status = 'running'; platform = 'Windows x64'; started_utc = [DateTime]::UtcNow.ToString('o')
    binary_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
    checks = [Collections.Generic.List[object]]::new()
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
