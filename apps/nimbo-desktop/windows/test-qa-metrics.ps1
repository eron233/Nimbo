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
