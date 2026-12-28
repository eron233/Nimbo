# Shared Windows GUI QA helpers. Dot-source from the dedicated smoke/benchmark scripts.
# Requires an interactive, otherwise-idle Windows x64 desktop and PowerShell 7.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'This QA harness only supports Windows x64.'
}
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
. "$PSScriptRoot/qa-http-fixture.ps1"
if (-not ('NimboQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;
namespace NimboQa {
    public static class Native {
        [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
        [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
        [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool repaint);
        [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
        struct ProcessEntry {
            public uint Size, Usage, Pid;
            public IntPtr DefaultHeap;
            public uint ModuleId, Threads, ParentPid;
            public int PriorityClass;
            public uint Flags;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst=260)] public string Exe;
        }
        [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
        [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool Process32FirstW(IntPtr snap, ref ProcessEntry entry);
        [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool Process32NextW(IntPtr snap, ref ProcessEntry entry);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
        public static Dictionary<int,int> Parents() {
            IntPtr snap=CreateToolhelp32Snapshot(2,0);
            if(snap==new IntPtr(-1)) throw new Win32Exception(Marshal.GetLastWin32Error());
            try {
                var map=new Dictionary<int,int>();
                var entry=new ProcessEntry();
                entry.Size=(uint)Marshal.SizeOf(typeof(ProcessEntry));
                if (!Process32FirstW(snap,ref entry)) throw new Win32Exception(Marshal.GetLastWin32Error());
                do { map[(int)entry.Pid]=(int)entry.ParentPid; }
                while(Process32NextW(snap,ref entry));
                int error=Marshal.GetLastWin32Error();
                if (error!=18) throw new Win32Exception(error);
                return map;
            } finally { CloseHandle(snap); }
        }
    }
}
'@
}

function New-QaScratch {
    $path = Join-Path ([IO.Path]::GetTempPath()) ('nimbo-qa-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $path | Out-Null
    return $path
}

function New-QaEvidence([string]$Base) {
    New-Item -ItemType Directory -Force $Base | Out-Null
    $path = Join-Path (Resolve-Path -LiteralPath $Base).Path ("run-" + [DateTime]::UtcNow.ToString("yyyyMMddTHHmmssZ") + "-" + [Guid]::NewGuid().ToString("N").Substring(0,8))
    New-Item -ItemType Directory -Path $path | Out-Null
    return $path
}

function Start-QaProcess([string]$Exe, [string[]]$Arguments, [string]$Profile, [string]$LaunchDirectory = '', [string]$TempDirectory = '') {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Exe
    $info.WorkingDirectory = if ($LaunchDirectory) { (Resolve-Path -LiteralPath $LaunchDirectory).Path } else { Split-Path -Parent $Exe }
    $info.UseShellExecute = $false
    # Guard against an inherited NIMBO_PROFILE referring to the actual user's data.
    $info.Environment['NIMBO_PROFILE'] = $Profile
    if ($TempDirectory) {
        # Optional private-mode QA root, created by the exclusive test.
        # Do not inherit or change the user's actual TEMP/TMP setting.
        $temp=(Resolve-Path -LiteralPath $TempDirectory).Path
        if (-not (Test-Path -LiteralPath $temp -PathType Container)) { throw 'QA temporary root unavailable.' }
        $info.Environment['TEMP']=$temp
        $info.Environment['TMP']=$temp
    }
    foreach ($arg in $Arguments) { $info.ArgumentList.Add($arg) }
    $process = [Diagnostics.Process]::Start($info)
    if (-not $process) { throw 'Could not launch the QA browser.' }
    return @{
        Root = $process
        RootStart = $process.StartTime.ToUniversalTime().Ticks
        Known = @{ ($process.Id) = $process.StartTime.ToUniversalTime().Ticks }
    }
}

# The process that draws the browser window: the browser itself, or, inside the sandbox,
# the contained child that the broker started (set by the sandboxed QA scripts as Ui).
function Get-QaUi($Run) {
    if ($Run.ContainsKey('Ui') -and $Run['Ui']) { return $Run['Ui'] }
    return $Run.Root
}

function Assert-QaAlive($Run) {
    $Run.Root.Refresh()
    if ($Run.Root.HasExited) { throw "Browser exited unexpectedly: $($Run.Root.ExitCode)" }
    if ($Run.ContainsKey('Ui') -and $Run['Ui'] -and $Run['Ui'] -ne $Run.Root) {
        $Run.Ui.Refresh()
        if ($Run.Ui.HasExited) { throw 'The sandboxed browser exited unexpectedly.' }
    }
}

function Get-QaProcessTree($Run) {
    # Kernel snapshot rather than repeatedly starting WMI services or enumerating every
    # process's performance counters. Only read metrics for the owned process tree.
    $parents = [NimboQa.Native]::Parents()
    $included = @{} # PID -> verified process creation ticks
    $records = [Collections.Generic.List[object]]::new()
    $unavailable = [Collections.Generic.List[int]]::new()
    foreach ($known in @($Run.Known.Keys)) {
        try {
            $p = [Diagnostics.Process]::GetProcessById([int]$known)
            try {
                if ($p.StartTime.ToUniversalTime().Ticks -eq $Run.Known[$known]) { $included[[int]$known] = $Run.Known[$known] }
            } finally { $p.Dispose() }
        } catch [ArgumentException] { }
          catch [ComponentModel.Win32Exception] { $unavailable.Add([int]$known) }
          catch [InvalidOperationException] { $unavailable.Add([int]$known) }
    }
    # Previously seen children remain tracked even if their intermediate parent exits.
    do {
        $changed = $false
        foreach ($pidValue in $parents.Keys) {
            $parent = $parents[$pidValue]
            if (-not $included.ContainsKey($parent) -or $included.ContainsKey($pidValue) -or $unavailable.Contains($pidValue)) { continue }
            try {
                $p = [Diagnostics.Process]::GetProcessById($pidValue)
                try {
                    $start = $p.StartTime.ToUniversalTime().Ticks
                    # A child cannot predate its parent. Reject stale PPID/PID reuse.
                    if ($start -lt $included[$parent] -or ($Run.Known.ContainsKey($pidValue) -and $Run.Known[$pidValue] -ne $start)) {
                        $unavailable.Add($pidValue)
                        continue
                    }
                    $included[$pidValue] = $start
                    $Run.Known[$pidValue] = $start
                    $changed = $true
                } finally { $p.Dispose() }
            } catch [ArgumentException] { $unavailable.Add($pidValue) }
              catch [ComponentModel.Win32Exception] { $unavailable.Add($pidValue) }
              catch [InvalidOperationException] { $unavailable.Add($pidValue) }
        }
    } while ($changed)
    foreach ($pidValue in $included.Keys) {
        try {
            $p = [Diagnostics.Process]::GetProcessById($pidValue)
            try {
                $start = $p.StartTime.ToUniversalTime().Ticks
                if ($start -lt $Run.RootStart -or $included[$pidValue] -ne $start) {
                    $unavailable.Add($pidValue)
                    continue
                }
                $Run.Known[$pidValue] = $start
                $records.Add([pscustomobject]@{
                    pid = $pidValue; start_ticks = $start; image = $p.ProcessName
                    parent_pid = $(if ($parents.ContainsKey($pidValue)) { $parents[$pidValue] } else { $null })
                    private_bytes = $p.PrivateMemorySize64
                    working_set_bytes = $p.WorkingSet64
                    cpu_seconds = $p.TotalProcessorTime.TotalSeconds
                })
            } finally { $p.Dispose() }
        } catch [ArgumentException] { $unavailable.Add($pidValue) }
          catch [ComponentModel.Win32Exception] { $unavailable.Add($pidValue) }
          catch [InvalidOperationException] { $unavailable.Add($pidValue) }
    }
    return [pscustomobject]@{ at_utc = [DateTime]::UtcNow.ToString('o'); processes = @($records.ToArray()); unavailable_pids = @($unavailable.ToArray()) }
}

function Close-QaProcess($Run, [switch]$RequireCleanExit) {
    if (-not $Run) { return }
    $root = $Run.Root
    $problem = $null
    try {
        $null = Get-QaProcessTree $Run
        $root.Refresh()
        if (-not $root.HasExited) {
            # A sandboxed browser draws its window from a contained child; closing that
            # window ends the child, and the broker then exits with the child's code.
            # Strict mode: scripts that never set Ui have no such key.
            $closer = if ($Run.ContainsKey('Ui') -and $Run['Ui']) { $Run['Ui'] } else { $root }
            if (-not $closer.CloseMainWindow() -or -not $root.WaitForExit(15000)) {
                $problem = 'Browser did not close normally.'
                $root.Kill($true)
                $null = $root.WaitForExit(5000)
            } elseif ($root.ExitCode -ne 0) { $problem = "Browser exit code $($root.ExitCode)." }
        } elseif ($RequireCleanExit) { $problem = "Browser had already exited with code $($root.ExitCode)." }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            $remaining = Get-QaProcessTree $Run
            if ($remaining.processes.Count -eq 0 -and $remaining.unavailable_pids.Count -eq 0) { break }
            Start-Sleep -Milliseconds 200
        } while ($clock.Elapsed.TotalSeconds -lt 5)
        if ($remaining.unavailable_pids.Count -gt 0 -and -not $problem) { $problem = 'Cannot prove that all tracked processes exited.' }
        if ($remaining.processes.Count -gt 0) {
            $problem = "Browser left $($remaining.processes.Count) tracked processes behind."
            foreach ($record in $remaining.processes) {
                # Never kill an unrelated process reusing a PID; check its start time.
                try {
                    $p = [Diagnostics.Process]::GetProcessById($record.pid)
                    try {
                        if ($p.StartTime.ToUniversalTime().Ticks -eq $record.start_ticks -and -not $p.HasExited) {
                            $p.Kill($true)
                            $null = $p.WaitForExit(5000)
                        }
                    } finally { $p.Dispose() }
                } catch [ArgumentException] { }
            }
        }
    } finally { $root.Dispose() }
    if ($RequireCleanExit -and $problem) { throw $problem }
    if ($problem) { Write-Warning $problem }
}

function Focus-QaWindow($Run, [int]$Seconds = 10) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $shell = New-Object -ComObject WScript.Shell
    try {
        while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
            Assert-QaAlive $Run
            $handle = (Get-QaUi $Run).MainWindowHandle
            if ($handle -ne [IntPtr]::Zero) {
                $null = [NimboQa.Native]::SetForegroundWindow($handle)
                if ([NimboQa.Native]::GetForegroundWindow() -eq $handle) { return $handle }
                $null = $shell.AppActivate((Get-QaUi $Run).Id)
                if ([NimboQa.Native]::GetForegroundWindow() -eq $handle) { return $handle }
            }
            Start-Sleep -Milliseconds 100
        }
        throw 'Cannot acquire the owned browser window; refusing to send keyboard input.'
    } finally { $null = [Runtime.InteropServices.Marshal]::ReleaseComObject($shell) }
}

function Send-QaShortcut($Run, [string]$Keys) {
    $handle = Focus-QaWindow $Run
    if ([NimboQa.Native]::GetForegroundWindow() -ne $handle) { throw 'QA lost focus before input.' }
    [Windows.Forms.SendKeys]::SendWait($Keys)
}

function Get-QaWindowRect($Run) {
    Assert-QaAlive $Run
    $handle = (Get-QaUi $Run).MainWindowHandle
    if ($handle -eq [IntPtr]::Zero) { return $null }
    $rect = [NimboQa.Native+Rect]::new()
    if (-not [NimboQa.Native]::GetWindowRect($handle, [ref]$rect)) { return $null }
    $desktop = [Windows.Forms.SystemInformation]::VirtualScreen
    $left = [Math]::Max($desktop.Left, $rect.Left)
    $top = [Math]::Max($desktop.Top, $rect.Top)
    $right = [Math]::Min($desktop.Right, $rect.Right)
    $bottom = [Math]::Min($desktop.Bottom, $rect.Bottom)
    if ($right -le $left -or $bottom -le $top) { return $null }
    return [Drawing.Rectangle]::new($left,$top,$right-$left,$bottom-$top)
}

function Set-QaWindowSize($Run, [int]$Width, [int]$Height) {
    $handle = Focus-QaWindow $Run
    $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $w = [Math]::Min($Width, $area.Width - 16); $h = [Math]::Min($Height, $area.Height - 16)
    if ($w -lt 500 -or $h -lt 400) { throw 'Desktop is too small for the controlled workload.' }
    $null = [NimboQa.Native]::ShowWindowAsync($handle, 9) # SW_RESTORE
    Start-Sleep -Milliseconds 200
    if (-not [NimboQa.Native]::MoveWindow($handle, $area.Left+8, $area.Top+8, $w, $h, $true)) {
        throw 'Cannot set the browser to the controlled window size.'
    }
    Start-Sleep -Milliseconds 300
    $rect = Get-QaWindowRect $Run
    if (-not $rect -or [Math]::Abs($rect.Width-$w) -gt 2 -or [Math]::Abs($rect.Height-$h) -gt 2) {
        throw 'Browser window does not match the controlled size.'
    }
    return $rect
}

function Measure-QaColor($Run, $Expected, [string]$ScreenshotPath) {
    # No full-screen capture: crop the owned foreground window only.
    $handle = (Get-QaUi $Run).MainWindowHandle
    if ($handle -eq [IntPtr]::Zero -or [NimboQa.Native]::GetForegroundWindow() -ne $handle) { return 0.0 }
    $rect = Get-QaWindowRect $Run
    if (-not $rect) { return 0.0 }
    $image = [Drawing.Bitmap]::new($rect.Width,$rect.Height)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        $graphics.CopyFromScreen($rect.Location,[Drawing.Point]::Empty,$rect.Size)
        $matches = 0; $total = 0
        for ($y=0; $y -lt $image.Height; $y += 24) {
            for ($x=0; $x -lt $image.Width; $x += 24) {
                $total++
                $pixel = $image.GetPixel($x,$y)
                if ([Math]::Abs($pixel.R-$Expected[0]) -le 12 -and [Math]::Abs($pixel.G-$Expected[1]) -le 12 -and [Math]::Abs($pixel.B-$Expected[2]) -le 12) { $matches++ }
            }
        }
        if ([NimboQa.Native]::GetForegroundWindow() -ne $handle) { return 0.0 }
        $share = $matches / $total
        if ($share -ge 0.22 -and $ScreenshotPath) {
            $image.Save($ScreenshotPath,[Drawing.Imaging.ImageFormat]::Png)
        }
        return $share
    } finally { $graphics.Dispose(); $image.Dispose() }
}

function New-QaPages([string]$Scratch, [int]$Count, [switch]$Workload, [Parameter(Mandatory)]$Fixture) {
    $colors = @('169b59','2358ab','b46718','8b359b','157d8e','a33356','436219','743d22','0350a8','655313')
    $pages = [Collections.Generic.List[object]]::new()
    for ($i=0; $i -lt $Count; $i++) {
        $hex = $colors[$i % $colors.Count]
        $rgb = @(0,2,4 | ForEach-Object { [Convert]::ToInt32($hex.Substring($_,2),16) })
        # Benchmark HTML bytes (including the title) must be reproducible
        # across separate comparison invocations. Keep random titles for
        # other smoke tests whose freshness checks intentionally use them.
        $title = if ($Workload) { "Nimbo-QA-Workload-v1-$Count-$($i+1)-end" } else { "Nimbo-QA-$($i+1)-$([Guid]::NewGuid().ToString('N').Substring(0,8))" }
        $path = Join-Path $Scratch "page-$($i+1).html"
        # Inline-only deterministic HTML: numeric loopback HTTP, no external resources, autoplay or credentials.
        # Visible title and dominant colour establish that JS executed and pixels reached the desktop.
        $rows = if ($Workload) { 800 + ($i % 3) * 600 } else { 20 }
        $html = @"
<!doctype html><html><head><meta charset="utf-8"><title>QA carregando</title>
<style>html,body{margin:0;min-height:100%;background:#d01010}body{font:16px Arial;color:white}
main{width:42%;padding:20px;box-sizing:border-box}article{display:grid;grid-template-columns:1fr 1fr;gap:4px}p{margin:0;padding:2px;background:#182531;color:white}</style>
</head><body><main><h1>QA sintético $($i+1)</h1><article id="list"></article></main>
<script>
const list=document.getElementById('list'), fragment=document.createDocumentFragment();
window.qaRows=[];
for(let i=0;i<$rows;i++){let item={index:i,label:'linha '+i};window.qaRows.push(item);
let p=document.createElement('p');p.textContent=item.label;fragment.appendChild(p);}
list.appendChild(fragment);
document.body.getBoundingClientRect();
document.documentElement.style.background='#$hex';document.body.style.background='#$hex';
document.title='$title';
</script></body></html>
"@
        $bytes = [Text.UTF8Encoding]::new($false).GetBytes($html)
        [IO.File]::WriteAllBytes($path,$bytes)
        $route = "/page-$($i+1)-$([Guid]::NewGuid().ToString('N')).html"
        $url = $Fixture.Register($route,$bytes)
        $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
        $pages.Add([pscustomobject]@{index=$i+1; title=$title; rgb=$rgb; route=$route; url=$url; rows=$rows; sha256=$hash})
    }
    return $pages.ToArray()
}

function Wait-QaPage($Run, [object[]]$Pages, [int]$TimeoutSeconds, [string]$ScreenshotPath) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $focused = $false
    while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        Assert-QaAlive $Run
        if ((Get-QaUi $Run).MainWindowHandle -ne [IntPtr]::Zero) {
            if (-not $focused) { $null = Focus-QaWindow $Run; $focused = $true }
            $title = (Get-QaUi $Run).MainWindowTitle
            foreach ($page in $Pages) {
                # Chrome/Nimbo use different app-name suffixes, but both expose document titles.
                if ($title.StartsWith($page.title,[StringComparison]::Ordinal)) {
                    $share = Measure-QaColor $Run $page.rgb $ScreenshotPath
                    if ($share -ge 0.22) {
                        return [pscustomobject]@{index=$page.index; title=$page.title; elapsed_ms=$clock.Elapsed.TotalMilliseconds; colour_share=$share}
                    }
                }
            }
        }
        Start-Sleep -Milliseconds 75
    }
    throw "Timed out waiting for title and pixels; actual title: $((Get-QaUi $Run).MainWindowTitle)"
}
