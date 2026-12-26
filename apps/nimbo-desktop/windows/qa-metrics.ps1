# Pure calculations used by the Windows comparison; no OS/network/browser actions.
function Measure-QaInterval($Before, $After, [double]$Seconds, [int]$LogicalProcessors, [double]$BeforeScanSeconds=0, [double]$AfterScanSeconds=0) {
    $previous = @{}
    foreach ($p in $Before.processes) { $previous["$($p.pid):$($p.start_ticks)"] = $p }
    $current = @{}
    foreach ($p in $After.processes) { $current["$($p.pid):$($p.start_ticks)"] = $p }
    $stable = $previous.Count -gt 0 -and $previous.Count -eq $current.Count -and
        $Before.unavailable_pids.Count -eq 0 -and $After.unavailable_pids.Count -eq 0 -and $Seconds -gt 0 -and $LogicalProcessors -gt 0
    $memoryComplete = $After.processes.Count -gt 0 -and $After.unavailable_pids.Count -eq 0
    $scanFraction = if ($Seconds -gt 0) { ($BeforeScanSeconds+$AfterScanSeconds)/2/$Seconds } else { [double]::PositiveInfinity }
    if ($BeforeScanSeconds -lt 0 -or $AfterScanSeconds -lt 0 -or $scanFraction -gt 0.20) { $stable = $false }
    $cpu = 0.0
    foreach ($key in $current.Keys) {
        if (-not $previous.ContainsKey($key)) { $stable = $false; continue }
        $delta = $current[$key].cpu_seconds - $previous[$key].cpu_seconds
        if ($delta -lt 0) { $stable = $false } else { $cpu += $delta }
    }
    [pscustomobject]@{
        elapsed_seconds = $Seconds
        process_count = $After.processes.Count
        complete = $stable # compatibility alias for earlier accounting tests
        cpu_complete = $stable
        memory_complete = $memoryComplete
        before_scan_seconds = $BeforeScanSeconds
        after_scan_seconds = $AfterScanSeconds
        scan_fraction = $(if ([double]::IsFinite($scanFraction)) { $scanFraction } else { $null })
        # Memory snapshots are incomplete when metrics were inaccessible; no summary uses them.
        private_bytes = $(if ($memoryComplete) { ($After.processes | Measure-Object private_bytes -Sum).Sum } else { $null })
        working_set_bytes = $(if ($memoryComplete) { ($After.processes | Measure-Object working_set_bytes -Sum).Sum } else { $null })
        cpu_total_machine_percent = $(if ($stable) { [Math]::Round($cpu / $Seconds / $LogicalProcessors * 100,4) } else { $null })
        cpu_core_equivalent_percent = $(if ($stable) { [Math]::Round($cpu / $Seconds * 100,4) } else { $null })
        tree = $After
    }
}

# Startup is a snapshot of surviving observed processes, not peak RAM or full
# CPU accounting. Exited short-lived children cannot contribute to this sum.
function Measure-QaStartupSnapshot($Tree) {
    $complete = $Tree.processes.Count -gt 0 -and $Tree.unavailable_pids.Count -eq 0
    [pscustomobject]@{
        complete=$complete
        private_bytes=$(if ($complete) { ($Tree.processes | Measure-Object private_bytes -Sum).Sum } else { $null })
        working_set_bytes=$(if ($complete) { ($Tree.processes | Measure-Object working_set_bytes -Sum).Sum } else { $null })
        observed_live_cpu_seconds=$(if ($complete) { ($Tree.processes | Measure-Object cpu_seconds -Sum).Sum } else { $null })
        tree=$Tree
    }
}

function Get-Median([double[]]$Values) {
    if ($Values.Count -eq 0) { return $null }
    $s = @($Values | Sort-Object)
    $middle = [int][Math]::Floor($s.Count/2)
    if ($s.Count % 2) { return $s[$middle] }
    return ($s[$middle-1]+$s[$middle])/2
}

# Keep timing, RAM and CPU pair selection independent, matched by profile mode,
# tab count, round, exact geometry and one passing run of each browser.
function Get-QaPairedRounds([object[]]$Runs,[int]$Tabs,[string]$Mode,[int]$Rounds,[int]$Samples) {
    $timing = [Collections.Generic.List[int]]::new()
    $startup = [Collections.Generic.List[int]]::new()
    $memory = [Collections.Generic.List[int]]::new()
    $cpu = [Collections.Generic.List[int]]::new()
    for ($round=1; $round -le $Rounds; $round++) {
        $pair = @($Runs | Where-Object { $_.tabs -eq $Tabs -and $_.profile_mode -eq $Mode -and $_.round -eq $round -and $_.status -eq 'pass' })
        if ($pair.Count -ne 2 -or @($pair | Where-Object browser -eq 'nimbo').Count -ne 1 -or @($pair | Where-Object browser -eq 'chrome').Count -ne 1) { continue }
        if ($pair[0].window_width -ne $pair[1].window_width -or $pair[0].window_height -ne $pair[1].window_height) { continue }
        $timing.Add($round)
        if ($pair[0].first_visible_tab -eq $pair[1].first_visible_tab -and @($pair | Where-Object { -not $_.startup_snapshot.complete }).Count -eq 0) { $startup.Add($round) }
        if (@($pair | Where-Object { $_.intervals.Count -ne $Samples -or @($_.intervals | Where-Object { -not $_.memory_complete }).Count -ne 0 }).Count -eq 0) { $memory.Add($round) }
        if (@($pair | Where-Object { $_.intervals.Count -ne $Samples -or @($_.intervals | Where-Object { -not $_.cpu_complete }).Count -ne 0 }).Count -eq 0) { $cpu.Add($round) }
    }
    [pscustomobject]@{timing=@($timing.ToArray());startup=@($startup.ToArray());memory=@($memory.ToArray());cpu=@($cpu.ToArray())}
}
