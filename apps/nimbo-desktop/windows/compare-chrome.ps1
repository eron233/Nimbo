#Requires -Version 7.0
# Manual same-machine comparison of the packaged Nimbo and Chrome.
# No arbitrary URLs, user profiles, external navigation, or security overrides.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [Parameter(Mandatory)][string]$ChromeExe,
    [string]$Evidence = "$PSScriptRoot/../target/compare-windows",
    [ValidateRange(1,10)][int[]]$TabCounts = @(1,5,10),
    [ValidateRange(1,10)][int]$Rounds = 3,
    [ValidateSet('fresh','reused')][string[]]$ProfileModes = @('fresh','reused'),
    [ValidateRange(1,30)][int]$SettleSeconds = 5,
    [ValidateRange(0,30)][int]$InterRunSeconds = 3,
    [ValidateRange(1,20)][int]$Samples = 5,
    [ValidateRange(1,10)][int]$SampleSeconds = 2,
    [ValidateRange(10,180)][int]$TimeoutSeconds = 45,
    [ValidateRange(500,1920)][int]$Width = 1000,
    [ValidateRange(400,1080)][int]$Height = 640,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'This sends keyboard input. Use an idle exclusive Windows test desktop, then pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
. "$PSScriptRoot/qa-metrics.ps1"
if (Get-Process nimbo,chrome -ErrorAction SilentlyContinue) {
    throw 'Close existing Nimbo/Chrome instances yourself before comparing. They will not be stopped by QA.'
}
$nimboExe = (Resolve-Path "$Package/nimbo.exe").Path
$ChromeExe = (Resolve-Path -LiteralPath $ChromeExe).Path
if ([IO.Path]::GetFileName($ChromeExe) -ine 'chrome.exe') { throw 'ChromeExe must refer to chrome.exe.' }
$TabCounts = @($TabCounts | Sort-Object -Unique)
$ProfileModes = @($ProfileModes | Select-Object -Unique)
if ($ProfileModes -notcontains 'fresh') { throw 'Reused-profile measurements require a matching fresh run.' }
$Evidence = New-QaEvidence $Evidence
"Evidence: $Evidence"
$scratch = New-QaScratch
$measurementFile = Join-Path $Evidence 'comparison.json'
$logical = [Environment]::ProcessorCount
$chromeSwitches = @('--no-first-run','--no-default-browser-check','--disable-sync','--disable-background-networking','--new-window')
$machine = [ordered]@{ os = [Environment]::OSVersion.VersionString; logical_processor_count = $logical }
try {
    $machine.processor = @(Get-CimInstance Win32_Processor | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors)
    $machine.total_physical_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    $machine.video = @(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion)
    $machine.windows_build = (Get-CimInstance Win32_OperatingSystem).BuildNumber
} catch { $machine.inventory_error = $_.Exception.Message }
$document = [ordered]@{
    schema = 2; status = 'running'; started_utc = [DateTime]::UtcNow.ToString('o'); machine = $machine
    nimbo_sha256 = (Get-FileHash -LiteralPath $nimboExe -Algorithm SHA256).Hash
    chrome_sha256 = (Get-FileHash -LiteralPath $ChromeExe -Algorithm SHA256).Hash
    chrome_file_version = (Get-Item -LiteralPath $ChromeExe).VersionInfo.FileVersion
    chrome_switches = $chromeSwitches
    profile_policy = 'fresh synthetic profile per browser/count/round; reused starts relaunch same synthetic profile after clean exit, with explicit command-line fixture URLs and session restore disabled for Nimbo; no sign-in'
    workload_policy = 'identical in-memory HTTP loopback HTML fixtures for both browsers per count; every tab activated and verified by JS title and painted pixels; default memory policy may suspend previously visited tabs; no external websites'
    timing_policy = 'observed wall time includes GUI input/polling; first-visible before resize is diagnostic; controlled first-visible includes resize; visit timings exclude screenshot saves; sequence wall time includes screenshots'
    startup_policy = 'first controlled visible page snapshot of live observed subtree; memory is not peak; CPU seconds lower bound excludes exited/unseen children; only compare same initial fixture tab'
    memory_policy = 'sum PrivateMemorySize64 (private committed bytes) and WorkingSet64 (resident, includes shared pages); never compare with Linux PSS; neither is total physical RAM uniquely attributable to the browser'
    cpu_policy = 'delta TotalProcessorTime of stable observed subtree / midpoint-to-midpoint wall time / logical CPUs; churn, inaccessible metrics or scan overhead >20% invalidate CPU; short-lived processes between snapshots may be missed'
    cache_policy = 'fresh-profile vs reused-profile starts, not machine-cold/warm cache; loopback Cache-Control:no-store and GET required on every run; OS cache not flushed; browser order alternates and reverses for reused phase'
    scope_limits = 'No GPU, GPU memory, network, energy, real-world public sites, speedometer or physical reference hardware claims unless measured separately. Hosted-runner samples do not represent the i3-2120.'
    config = @{tab_counts=$TabCounts;rounds=$Rounds;profile_modes=$ProfileModes;settle_seconds=$SettleSeconds;inter_run_seconds=$InterRunSeconds;samples=$Samples;interval_seconds=$SampleSeconds;requested_width=$Width;requested_height=$Height}
    workloads = [Collections.Generic.List[object]]::new()
    runs = [Collections.Generic.List[object]]::new()
}
function Save-Comparison { $document | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $measurementFile -Encoding utf8 }

function Run-Comparison([string]$Browser, [int]$Round, [object[]]$Pages, $Fixture, [string]$Mode) {
    if (Get-Process nimbo,chrome -ErrorAction SilentlyContinue) { throw 'Unexpected browser process exists between runs.' }
    $count = $Pages.Count
    $profile = Join-Path $scratch "$Browser-$count-$Round"
    $folder = Join-Path $Evidence "$Browser-$count-$Round-$Mode"
    New-Item -ItemType Directory -Force $folder | Out-Null
    $entry = [ordered]@{
        browser = $Browser; round = $Round; tabs = $count; status = 'running'; profile_mode = $Mode
        page_visits = [Collections.Generic.List[object]]::new()
        intervals = [Collections.Generic.List[object]]::new()
    }
    $document.runs.Add($entry)
    $run = $null
    try {
        if ($Mode -eq 'fresh') {
            if (Test-Path -LiteralPath $profile) { throw 'Fresh synthetic profile already exists.' }
            New-Item -ItemType Directory -Path $profile | Out-Null
            if ($Browser -eq 'nimbo') {
                # Deliberately disable session restore in this disposable profile
                # for BOTH phases, otherwise warm CLI URLs duplicate saved tabs.
                '{"restore_session":false}' | Set-Content -LiteralPath (Join-Path $profile 'settings.json') -Encoding utf8
            }
        } elseif (-not (Test-Path -LiteralPath $profile -PathType Container)) { throw 'Reused synthetic profile missing.' }
        if ($InterRunSeconds -gt 0) { Start-Sleep -Seconds $InterRunSeconds }
        try { $entry.host_available_physical_bytes_before_run = [long](Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory * 1KB } catch { $entry.host_inventory_error = $_.Exception.Message }
        $beforeCounts = @(Get-QaFixtureCounts $Fixture $Pages)
        $urls = @($Pages | ForEach-Object { $_.url })
        $startup = [Diagnostics.Stopwatch]::StartNew()
        if ($Browser -eq 'nimbo') {
            $run = Start-QaProcess $nimboExe (@('--profile',$profile) + $urls) $profile
        } else {
            $run = Start-QaProcess $ChromeExe (@("--user-data-dir=$profile") + $chromeSwitches + $urls) $profile
        }
        $first = Wait-QaPage $run $Pages $TimeoutSeconds $null
        $entry.first_visible_ms = $startup.Elapsed.TotalMilliseconds
        $entry.first_visible_tab = $first.index
        $rect = Set-QaWindowSize $run $Width $Height
        $entry.window_width = $rect.Width; $entry.window_height = $rect.Height
        $controlled = Wait-QaPage $run @($Pages[$first.index-1]) $TimeoutSeconds $null
        $entry.first_visible_controlled_ms = $startup.Elapsed.TotalMilliseconds
        $entry.startup_snapshot = Measure-QaStartupSnapshot (Get-QaProcessTree $run)
        $entry.startup_snapshot_observed_ms = $startup.Elapsed.TotalMilliseconds
        $entry.startup_snapshot_scan_ms = $entry.startup_snapshot_observed_ms - $entry.first_visible_controlled_ms
        $null = Wait-QaPage $run @($Pages[$controlled.index-1]) $TimeoutSeconds (Join-Path $folder 'first-visible.png')
        # Time the same visit sequence in both browsers; CLI may only load the active
        # tab on startup. Force every tab visible before sampling memory or CPU.
        $sequence = [Diagnostics.Stopwatch]::StartNew()
        for ($i=0; $i -lt $count; $i++) {
            $visit = [Diagnostics.Stopwatch]::StartNew()
            if ($i -eq 0) { Send-QaShortcut $run '^1' } else { Send-QaShortcut $run '^{TAB}' }
            $ready = Wait-QaPage $run @($Pages[$i]) $TimeoutSeconds $null
            $entry.page_visits.Add([pscustomobject]@{index=$ready.index;observed_ms=$visit.Elapsed.TotalMilliseconds;colour_share=$ready.colour_share})
            $null = Wait-QaPage $run @($Pages[$i]) $TimeoutSeconds (Join-Path $folder "tab-$($i+1).png")
        }
        $entry.sequence_wall_ms = $sequence.Elapsed.TotalMilliseconds
        $entry.all_tabs_visited_ms = ($entry.page_visits | Measure-Object observed_ms -Sum).Sum
        # Same final active tab/geometry; return to the event loop and allow work to settle.
        Start-Sleep -Seconds $SettleSeconds
        $null = Wait-QaPage $run @($Pages[-1]) $TimeoutSeconds $null
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $scanStart = $clock.Elapsed.TotalSeconds
        $before = Get-QaProcessTree $run
        $scanEnd = $clock.Elapsed.TotalSeconds
        $previousAt = ($scanStart+$scanEnd)/2
        $previousScan = $scanEnd-$scanStart
        $entry.initial_tree = $before
        $entry.initial_scan_seconds = $previousScan
        for ($sample=0; $sample -lt $Samples; $sample++) {
            Start-Sleep -Seconds $SampleSeconds
            Assert-QaAlive $run
            $scanStart = $clock.Elapsed.TotalSeconds
            $after = Get-QaProcessTree $run
            $scanEnd = $clock.Elapsed.TotalSeconds
            $now = ($scanStart+$scanEnd)/2
            $scan = $scanEnd-$scanStart
            $entry.intervals.Add((Measure-QaInterval $before $after ($now-$previousAt) $logical $previousScan $scan))
            $before = $after; $previousAt = $now; $previousScan = $scan
        }
        try { Close-QaProcess $run -RequireCleanExit } finally { $run = $null }
        $afterCounts = @(Get-QaFixtureCounts $Fixture $Pages -RequireVisited)
        $entry.fixture_requests = @(
            for ($i=0; $i -lt $afterCounts.Count; $i++) {
                $delta = $afterCounts[$i].requests - $beforeCounts[$i].requests
                if ($delta -lt 1) { throw "Browser did not retrieve fixture page $($afterCounts[$i].index) in this run." }
                [pscustomobject]@{index=$afterCounts[$i].index;sha256=$afterCounts[$i].sha256;requests=$delta}
            }
        )
        $entry.status = 'pass'
        "$Browser / $count tabs / round $Round / ${Mode}: visited every tab; $(@($entry.intervals | Where-Object cpu_complete).Count)/$Samples stable CPU samples; $(@($entry.intervals | Where-Object memory_complete).Count)/$Samples complete memory snapshots"
    } catch {
        $entry.status = 'fail'; $entry.error = $_.Exception.Message
        throw
    } finally {
        try { if ($run) { Close-QaProcess $run } } finally { Save-Comparison }
    }
}

try {
    foreach ($count in $TabCounts) {
        $pageFolder = Join-Path $scratch "fixture-$count"
        New-Item -ItemType Directory -Path $pageFolder | Out-Null
        $fixture = New-QaHttpFixture
        try {
            $pages = @(New-QaPages $pageFolder $count -Workload -Fixture $fixture)
            $document.workloads.Add([pscustomobject]@{tabs=$count;pages=@($pages | Select-Object index,rows,sha256)})
            for ($round=1; $round -le $Rounds; $round++) {
                $order = if ($round % 2 -eq 1) { @('nimbo','chrome') } else { @('chrome','nimbo') }
                foreach ($browser in $order) { Run-Comparison $browser $round $pages $fixture 'fresh' }
                if ($ProfileModes -contains 'reused') {
                    $reverse = @($order[1],$order[0])
                    foreach ($browser in $reverse) { Run-Comparison $browser $round $pages $fixture 'reused' }
                }
            }
        } finally { $fixture.Dispose() }
    }
    # Pair each metric independently: process churn invalidates CPU deltas,
    # not a complete endpoint memory snapshot or proven GUI timing.
    $rows = [Collections.Generic.List[object]]::new()
    foreach ($count in $TabCounts) {
        foreach ($mode in $ProfileModes) {
            $pairs = Get-QaPairedRounds @($document.runs.ToArray()) $count $mode $Rounds $Samples
            foreach ($browser in @('nimbo','chrome')) {
                $runs = @($document.runs | Where-Object { $_.tabs -eq $count -and $_.browser -eq $browser -and $_.profile_mode -eq $mode -and $_.status -eq 'pass' })
                $memory = @($runs | Where-Object { $_.round -in $pairs.memory })
                $cpu = @($runs | Where-Object { $_.round -in $pairs.cpu })
                $timing = @($runs | Where-Object { $_.round -in $pairs.timing })
                $startupRuns = @($runs | Where-Object { $_.round -in $pairs.startup })
                $rows.Add([pscustomobject]@{
                    browser=$browser; tabs=$count; profile_mode=$mode
                    paired_memory_rounds=$memory.Count; paired_cpu_rounds=$cpu.Count; paired_timing_rounds=$timing.Count; paired_startup_rounds=$startupRuns.Count
                    private_committed_mib_median=(Get-Median @($memory | ForEach-Object { Get-Median @($_.intervals | ForEach-Object { $_.private_bytes / 1MB }) }))
                    working_set_sum_mib_median=(Get-Median @($memory | ForEach-Object { Get-Median @($_.intervals | ForEach-Object { $_.working_set_bytes / 1MB }) }))
                    cpu_total_machine_percent_median=(Get-Median @($cpu | ForEach-Object { Get-Median @($_.intervals | ForEach-Object cpu_total_machine_percent) }))
                    first_visible_controlled_ms_median=(Get-Median @($startupRuns | ForEach-Object first_visible_controlled_ms))
                    startup_live_private_mib_median=(Get-Median @($startupRuns | ForEach-Object { $_.startup_snapshot.private_bytes / 1MB }))
                    startup_live_working_set_mib_median=(Get-Median @($startupRuns | ForEach-Object { $_.startup_snapshot.working_set_bytes / 1MB }))
                    startup_observed_live_cpu_seconds_median=(Get-Median @($startupRuns | ForEach-Object { $_.startup_snapshot.observed_live_cpu_seconds }))
                    all_tabs_visited_ms_median=(Get-Median @($timing | ForEach-Object all_tabs_visited_ms))
                })
            }
        }
    }
    $document.summary = @($rows.ToArray())
    $rows | Export-Csv -NoTypeInformation -Encoding utf8 -LiteralPath (Join-Path $Evidence 'summary.csv')
    $rows | Format-Table -AutoSize | Out-Host
    $document.status = if (@($rows | Where-Object { $_.paired_memory_rounds -lt $Rounds -or $_.paired_cpu_rounds -lt $Rounds -or  $_.paired_timing_rounds -lt $Rounds -or $_.paired_startup_rounds -lt $Rounds }).Count -eq 0) { 'complete' } else { 'inconclusive-samples' }
} catch {
    $document.status = 'fail'; $document.error = $_.Exception.Message
    throw
} finally {
    $document.finished_utc = [DateTime]::UtcNow.ToString('o')
    Save-Comparison
    Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
}
