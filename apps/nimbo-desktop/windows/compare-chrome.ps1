#Requires -Version 7.0
# Manual same-machine comparison of the packaged Nimbo and Chrome.
# No arbitrary URLs, user profiles, external navigation, or security overrides.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [Parameter(Mandatory)][string]$ChromeExe,
    [string]$Evidence = "$PSScriptRoot/../target/compare-windows",
    [ValidateRange(1,10)][int[]]$TabCounts = @(1,5,10),
    [ValidateRange(1,10)][int]$Rounds = 3,
    [ValidateRange(1,30)][int]$SettleSeconds = 5,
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
    schema = 1; status = 'running'; started_utc = [DateTime]::UtcNow.ToString('o'); machine = $machine
    nimbo_sha256 = (Get-FileHash -LiteralPath $nimboExe -Algorithm SHA256).Hash
    chrome_sha256 = (Get-FileHash -LiteralPath $ChromeExe -Algorithm SHA256).Hash
    chrome_file_version = (Get-Item -LiteralPath $ChromeExe).VersionInfo.FileVersion
    chrome_switches = $chromeSwitches
    profile_policy = 'fresh synthetic profile each run; no sign-in; Chrome background networking disabled for this laboratory run'
    workload_policy = 'identical in-memory HTTP loopback HTML fixtures for both browsers per count; every tab activated and verified by JS title and painted pixels; default memory policy may suspend previously visited tabs; no external websites'
    timing_policy = 'observed wall time includes GUI input/polling; first-visible includes each browser native startup behaviour, not equivalent single-page load latency for multi-tab runs'
    memory_policy = 'sum PrivateMemorySize64 (private committed bytes) and WorkingSet64 (resident, includes shared pages); never compare with Linux PSS; neither is total physical RAM uniquely attributable to the browser'
    cpu_policy = 'difference in TotalProcessorTime of stable subtree across timed samples / elapsed wall time / logical CPUs; churn or inaccessible process means sample incomplete'
    cache_policy = 'new browser profile per run, loopback response Cache-Control:no-store; OS cache not flushed; browser order alternates by round'
    scope_limits = 'No GPU, GPU memory, network, energy, real-world public sites, speedometer or physical reference hardware claims unless measured separately. Hosted-runner samples do not represent the i3-2120.'
    config = @{tab_counts=$TabCounts;rounds=$Rounds;settle_seconds=$SettleSeconds;samples=$Samples;interval_seconds=$SampleSeconds;requested_width=$Width;requested_height=$Height}
    workloads = [Collections.Generic.List[object]]::new()
    runs = [Collections.Generic.List[object]]::new()
}
function Save-Comparison { $document | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $measurementFile -Encoding utf8 }

function Run-Comparison([string]$Browser, [int]$Round, [object[]]$Pages, $Fixture) {
    if (Get-Process nimbo,chrome -ErrorAction SilentlyContinue) { throw 'Unexpected browser process exists between runs.' }
    $count = $Pages.Count
    $profile = Join-Path $scratch "$Browser-$count-$Round"
    $folder = Join-Path $Evidence "$Browser-$count-$Round"
    New-Item -ItemType Directory -Force $folder | Out-Null
    $entry = [ordered]@{
        browser = $Browser; round = $Round; tabs = $count; status = 'running'; profile_mode = 'fresh'
        page_visits = [Collections.Generic.List[object]]::new()
        intervals = [Collections.Generic.List[object]]::new()
    }
    $document.runs.Add($entry)
    $run = $null
    try {
        $beforeCounts = @(Get-QaFixtureCounts $Fixture $Pages)
        $urls = @($Pages | ForEach-Object { $_.url })
        $startup = [Diagnostics.Stopwatch]::StartNew()
        if ($Browser -eq 'nimbo') {
            $run = Start-QaProcess $nimboExe (@('--profile',$profile) + $urls) $profile
        } else {
            $run = Start-QaProcess $ChromeExe (@("--user-data-dir=$profile") + $chromeSwitches + $urls) $profile
        }
        $first = Wait-QaPage $run $Pages $TimeoutSeconds (Join-Path $folder 'first-visible.png')
        $entry.first_visible_ms = $startup.Elapsed.TotalMilliseconds
        $entry.first_visible_tab = $first.index
        $rect = Set-QaWindowSize $run $Width $Height
        $entry.window_width = $rect.Width; $entry.window_height = $rect.Height
        # Time the same visit sequence in both browsers; CLI may only load the active
        # tab on startup. Force every tab visible before sampling memory or CPU.
        $sequence = [Diagnostics.Stopwatch]::StartNew()
        for ($i=0; $i -lt $count; $i++) {
            $visit = [Diagnostics.Stopwatch]::StartNew()
            if ($i -eq 0) { Send-QaShortcut $run '^1' } else { Send-QaShortcut $run '^{TAB}' }
            $ready = Wait-QaPage $run @($Pages[$i]) $TimeoutSeconds (Join-Path $folder "tab-$($i+1).png")
            $entry.page_visits.Add([pscustomobject]@{index=$ready.index;observed_ms=$visit.Elapsed.TotalMilliseconds;colour_share=$ready.colour_share})
        }
        $entry.all_tabs_visited_ms = $sequence.Elapsed.TotalMilliseconds
        # Same final active tab/geometry; return to the event loop and allow work to settle.
        Start-Sleep -Seconds $SettleSeconds
        $null = Wait-QaPage $run @($Pages[-1]) $TimeoutSeconds $null
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $before = Get-QaProcessTree $run
        $previousAt = $clock.Elapsed.TotalSeconds
        $entry.initial_tree = $before
        for ($sample=0; $sample -lt $Samples; $sample++) {
            Start-Sleep -Seconds $SampleSeconds
            Assert-QaAlive $run
            $after = Get-QaProcessTree $run
            $now = $clock.Elapsed.TotalSeconds
            $entry.intervals.Add((Measure-QaInterval $before $after ($now-$previousAt) $logical))
            $before = $after; $previousAt = $now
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
        "$Browser / $count tabs / round ${Round}: visited every tab; $(@($entry.intervals | Where-Object complete).Count)/$Samples stable process-tree samples"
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
                foreach ($browser in $order) { Run-Comparison $browser $round $pages $fixture }
            }
        } finally { $fixture.Dispose() }
    }
    # Only produce directly comparable medians for pairs with the same dimensions
    # and complete stable resource samples. Raw runs remain present even if excluded.
    $rows = [Collections.Generic.List[object]]::new()
    foreach ($count in $TabCounts) {
        $pairedRounds = [Collections.Generic.List[int]]::new()
        for ($round=1; $round -le $Rounds; $round++) {
            $pair = @($document.runs | Where-Object { $_.tabs -eq $count -and $_.round -eq $round -and $_.status -eq 'pass' })
            if ($pair.Count -ne 2) { continue }
            if ($pair[0].window_width -ne $pair[1].window_width -or $pair[0].window_height -ne $pair[1].window_height) { continue }
            if (@($pair | Where-Object { @($_.intervals | Where-Object { -not $_.complete }).Count -ne 0 }).Count -eq 0) { $pairedRounds.Add($round) }
        }
        foreach ($browser in @('nimbo','chrome')) {
            $runs = @($document.runs | Where-Object { $_.tabs -eq $count -and $_.browser -eq $browser -and $pairedRounds.Contains($_.round) })
            $privateRunMedians = @($runs | ForEach-Object { Get-Median @($_.intervals | ForEach-Object { $_.private_bytes / 1MB }) })
            $workingRunMedians = @($runs | ForEach-Object { Get-Median @($_.intervals | ForEach-Object { $_.working_set_bytes / 1MB }) })
            $cpuRunMedians = @($runs | ForEach-Object { Get-Median @($_.intervals | ForEach-Object { $_.cpu_total_machine_percent }) })
            $rows.Add([pscustomobject]@{
                browser=$browser; tabs=$count; paired_rounds=$runs.Count
                private_committed_mib_median=(Get-Median $privateRunMedians)
                working_set_sum_mib_median=(Get-Median $workingRunMedians)
                cpu_total_machine_percent_median=(Get-Median $cpuRunMedians)
                all_tabs_visited_ms_median=(Get-Median @($runs | ForEach-Object all_tabs_visited_ms))
            })
        }
    }
    $document.summary = @($rows.ToArray())
    $rows | Export-Csv -NoTypeInformation -Encoding utf8 -LiteralPath (Join-Path $Evidence 'summary.csv')
    $rows | Format-Table -AutoSize | Out-Host
    $document.status = if (@($rows | Where-Object paired_rounds -lt $Rounds).Count -eq 0) { 'complete' } else { 'inconclusive-samples' }
} catch {
    $document.status = 'fail'; $document.error = $_.Exception.Message
    throw
} finally {
    $document.finished_utc = [DateTime]::UtcNow.ToString('o')
    Save-Comparison
    Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
}
