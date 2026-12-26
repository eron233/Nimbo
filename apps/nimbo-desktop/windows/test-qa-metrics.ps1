#Requires -Version 7.0
# Synthetic accounting checks only; not a browser benchmark or Windows GUI proof.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. "$PSScriptRoot/qa-metrics.ps1"
function Assert-Equal($Actual,$Expected,[string]$Message) {
    if ($Actual -ne $Expected) { throw "$Message (expected $Expected, got $Actual)" }
}
function Point($PidValue,$StartTicks,$Private,$Working,$Cpu) {
    [pscustomobject]@{pid=$PidValue;start_ticks=$StartTicks;private_bytes=$Private;working_set_bytes=$Working;cpu_seconds=$Cpu}
}
function Tree([object[]]$Processes,[int[]]$Missing=@()) {
    [pscustomobject]@{processes=@($Processes);unavailable_pids=@($Missing)}
}
$before = Tree @((Point 11 10 200 300 3),(Point 12 11 100 200 2))
$after = Tree @((Point 11 10 250 400 4.5),(Point 12 11 125 250 2.5))
$sample = Measure-QaInterval $before $after 2 4
Assert-Equal $sample.complete $true 'Stable identity set'
Assert-Equal $sample.private_bytes 375 'Sum private committed bytes'
Assert-Equal $sample.working_set_bytes 650 'Sum working sets, not PSS'
Assert-Equal $sample.cpu_total_machine_percent 25 'Normalize to total 4 logical CPUs'
Assert-Equal $sample.cpu_core_equivalent_percent 100 'Core-equivalent CPU'
$recycled = Measure-QaInterval $before (Tree @((Point 11 999 500 600 8),(Point 12 11 125 250 2.5))) 2 4
Assert-Equal $recycled.complete $false 'Reused PID invalidates CPU comparison'
Assert-Equal $recycled.cpu_total_machine_percent $null 'No CPU number for churn'
$missing = Measure-QaInterval $before (Tree @((Point 11 10 250 400 4.5)) @(12)) 2 4
Assert-Equal $missing.complete $false 'Unreadable child invalidates comparison'
Assert-Equal $missing.private_bytes $null 'Do not report partial memory as total'
$backwards = Measure-QaInterval $before (Tree @((Point 11 10 250 400 1),(Point 12 11 125 250 2.5))) 2 4
Assert-Equal $backwards.complete $false 'Decreasing CPU counter invalidates comparison'
Assert-Equal (Get-Median @(9,1,3)) 3 'Odd median'
Assert-Equal (Get-Median @(1,9,4,7)) 5.5 'Even median'
Assert-Equal (Get-Median @()) $null 'No aggregate for missing samples'
'ok: process-tree accounting, recycled/missing identities, CPU normalization, medians'

Assert-Equal $recycled.memory_complete $true 'Identity churn does not invalidate complete memory snapshot'
Assert-Equal $missing.memory_complete $false 'Missing metrics invalidate memory snapshot'
$empty = Measure-QaInterval $before (Tree @()) 2 4
Assert-Equal $empty.memory_complete $false 'No live process tree is not a zero-byte browser'
Assert-Equal $empty.private_bytes $null 'No memory total when tree empty'
$overhead = Measure-QaInterval $before $after 2 4 0.5 0.5
Assert-Equal $overhead.cpu_complete $false 'Scan overhead over one fifth invalidates CPU'
Assert-Equal $overhead.memory_complete $true 'CPU scan overhead not treated as missing RAM'
$startup = Measure-QaStartupSnapshot $after
Assert-Equal $startup.private_bytes 375 'Startup snapshot uses live tree private bytes'
Assert-Equal $startup.observed_live_cpu_seconds 7 'Startup counts surviving observed cumulative CPU only'
Assert-Equal (Measure-QaStartupSnapshot (Tree @() @(99))).complete $false 'Missing startup snapshot invalid'
function RunPoint($Browser,$Round,$Mode,$Interval,$FirstTab=1,$Width=1000) {
    [pscustomobject]@{browser=$Browser;round=$Round;tabs=5;profile_mode=$Mode;status='pass';window_width=$Width;window_height=640;first_visible_tab=$FirstTab;startup_snapshot=$startup;intervals=@($Interval)}
}
$runs = @(
    (RunPoint 'nimbo' 1 'fresh' $sample),(RunPoint 'chrome' 1 'fresh' $recycled),
    (RunPoint 'nimbo' 2 'fresh' $sample),(RunPoint 'chrome' 2 'fresh' $sample 2),
    (RunPoint 'nimbo' 3 'fresh' $sample),(RunPoint 'chrome' 3 'fresh' $sample 1 999),
    (RunPoint 'nimbo' 1 'reused' $sample),(RunPoint 'chrome' 1 'reused' $sample),
    (RunPoint 'nimbo' 4 'fresh' $sample),(RunPoint 'nimbo' 4 'fresh' $sample)
)
$pairs = Get-QaPairedRounds $runs 5 'fresh' 4 1
Assert-Equal ($pairs.timing -join ',') '1,2' 'Timing matches exact geometry and browser pair'
Assert-Equal ($pairs.memory -join ',') '1,2' 'Memory independent from CPU churn'
Assert-Equal ($pairs.cpu -join ',') '2' 'CPU excludes churn independently'
Assert-Equal ($pairs.startup -join ',') '1' 'Startup excludes different initially visible fixture'
Assert-Equal ((Get-QaPairedRounds $runs 5 'reused' 4 1).cpu -join ',') '1' 'Warm profile paired separately'
'ok: independent startup/timing/memory/CPU pairs, scan overhead and profile phases'
