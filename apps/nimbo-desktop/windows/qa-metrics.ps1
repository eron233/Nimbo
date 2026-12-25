# Pure calculations used by the Windows comparison; no OS/network/browser actions.
function Measure-QaInterval($Before, $After, [double]$Seconds, [int]$LogicalProcessors) {
    $previous = @{}
    foreach ($p in $Before.processes) { $previous["$($p.pid):$($p.start_ticks)"] = $p }
    $current = @{}
    foreach ($p in $After.processes) { $current["$($p.pid):$($p.start_ticks)"] = $p }
    $stable = $previous.Count -gt 0 -and $previous.Count -eq $current.Count -and
        $Before.unavailable_pids.Count -eq 0 -and $After.unavailable_pids.Count -eq 0 -and $Seconds -gt 0 -and $LogicalProcessors -gt 0
    $cpu = 0.0
    foreach ($key in $current.Keys) {
        if (-not $previous.ContainsKey($key)) { $stable = $false; continue }
        $delta = $current[$key].cpu_seconds - $previous[$key].cpu_seconds
        if ($delta -lt 0) { $stable = $false } else { $cpu += $delta }
    }
    [pscustomobject]@{
        elapsed_seconds = $Seconds
        process_count = $After.processes.Count
        complete = $stable
        # Memory snapshots are incomplete when metrics were inaccessible; no summary uses them.
        private_bytes = $(if ($After.unavailable_pids.Count -eq 0) { ($After.processes | Measure-Object private_bytes -Sum).Sum } else { $null })
        working_set_bytes = $(if ($After.unavailable_pids.Count -eq 0) { ($After.processes | Measure-Object working_set_bytes -Sum).Sum } else { $null })
        cpu_total_machine_percent = $(if ($stable) { [Math]::Round($cpu / $Seconds / $LogicalProcessors * 100,4) } else { $null })
        cpu_core_equivalent_percent = $(if ($stable) { [Math]::Round($cpu / $Seconds * 100,4) } else { $null })
        tree = $After
    }
}

function Get-Median([double[]]$Values) {
    if ($Values.Count -eq 0) { return $null }
    $s = @($Values | Sort-Object)
    $middle = [int][Math]::Floor($s.Count/2)
    if ($s.Count % 2) { return $s[$middle] }
    return ($s[$middle-1]+$s[$middle])/2
}
