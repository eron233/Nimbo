param(
    [string]$Binary = 'target/release/nimbo-desktop.exe',
    [ValidateRange(1,10)][int]$Samples = 5
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'This probe requires Windows x64.'
}
$exe = Get-Item -LiteralPath $Binary
if ($exe.Name -cne 'nimbo-desktop.exe' -or $exe.PSIsContainer) {
    throw 'Use only the local Release executable of this laboratory.'
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class NimboWindowProbe {
    [DllImport("user32.dll")] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern IntPtr GetProcessWindowStation();
    [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern bool GetUserObjectInformation(IntPtr obj, int index, StringBuilder info, uint bytes, out uint required);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out Rect client);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder value, int capacity);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr parent, int id);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", CharSet=CharSet.Unicode, ExactSpelling=true)]
    static extern IntPtr ReadText(IntPtr hwnd, uint message, UIntPtr count, StringBuilder text, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", EntryPoint="PostMessageW", ExactSpelling=true)]
    static extern bool PostMessage(IntPtr hwnd, uint message, UIntPtr wp, IntPtr lp);

    static string NameOf(IntPtr obj) {
        if (obj == IntPtr.Zero) return null;
        var name = new StringBuilder(128);
        uint required;
        return GetUserObjectInformation(obj, 2, name, (uint)(name.Capacity * 2), out required)
            ? name.ToString() : null;
    }
    public static bool InputDesktopAvailable() {
        if (NameOf(GetProcessWindowStation()) != "WinSta0") return false;
        IntPtr desktop = OpenInputDesktop(0, false, 1); // DESKTOP_READOBJECTS only
        if (desktop == IntPtr.Zero) return false;
        try {
            string input = NameOf(desktop);
            return input != null && input == NameOf(GetThreadDesktop(GetCurrentThreadId()));
        } finally { CloseDesktop(desktop); }
    }
    static bool Owned(IntPtr hwnd, uint expected) {
        uint pid;
        return hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out pid) != 0 && pid == expected;
    }
    static bool IsLab(IntPtr hwnd, uint pid) {
        if (!Owned(hwnd, pid)) return false;
        var name = new StringBuilder(80);
        return GetClassName(hwnd, name, name.Capacity) != 0 && name.ToString() == "NimboOfflineLaboratory";
    }
    public static bool Responsive(IntPtr hwnd, uint pid) {
        if (!IsLab(hwnd, pid) || !IsWindowVisible(hwnd) || IsIconic(hwnd)) return false;
        Rect rect;
        if (!GetClientRect(hwnd, out rect) || rect.Right <= rect.Left || rect.Bottom <= rect.Top) return false;
        IntPtr address = GetDlgItem(hwnd, 110);
        if (!Owned(address, pid)) return false;
        var text = new StringBuilder(128);
        UIntPtr count;
        return ReadText(address, 0x000d, (UIntPtr)128, text, 0x23, 100, out count) != IntPtr.Zero &&
            text.ToString() == "nimbo://newtab";
    }
    public static bool CloseLab(IntPtr hwnd, uint pid) {
        return IsLab(hwnd, pid) && PostMessage(hwnd, 0x0010, UIntPtr.Zero, IntPtr.Zero);
    }
}
'@
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ($session -eq 0 -or -not [Environment]::UserInteractive -or -not [NimboWindowProbe]::InputDesktopAvailable()) {
    Write-Output 'Native window probe: blocked; runner lacks an eligible input desktop. No launches.'
    return
}
$times = @()
$resources = @()
for ($i = 0; $i -lt $Samples; $i++) {
    $info = [Diagnostics.ProcessStartInfo]::new($exe.FullName)
    $info.UseShellExecute = $false
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($info)
    try {
        $hwnd = [IntPtr]::Zero
        while ($clock.ElapsedMilliseconds -lt 5000 -and -not $process.HasExited) {
            $process.Refresh()
            $hwnd = $process.MainWindowHandle
            if ([NimboWindowProbe]::Responsive($hwnd, [uint32]$process.Id)) { break }
            Start-Sleep -Milliseconds 10
        }
        if ($clock.ElapsedMilliseconds -ge 5000 -or $process.HasExited) {
            throw 'Own lab window did not become observable and responsive.'
        }
        $times += [Math]::Round($clock.Elapsed.TotalMilliseconds, 3)
        $process.Refresh()
        $cpuStart = $process.TotalProcessorTime.TotalMilliseconds
        $idleClock = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Milliseconds 1000
        $process.Refresh()
        $cpuEnd = $process.TotalProcessorTime.TotalMilliseconds
        $idleClock.Stop()
        $working = $process.WorkingSet64
        $private = $process.PrivateMemorySize64
        $idleMs = $idleClock.Elapsed.TotalMilliseconds
        if ($cpuStart -lt 0 -or $cpuEnd -lt $cpuStart -or $idleMs -le 0 -or
            $working -le 0 -or $private -le 0) {
            throw 'Invalid CPU or memory counters returned by the owned process.'
        }
        $sample = [ordered]@{
            run = $i + 1
            cpu_ms_at_ready = [Math]::Round($cpuStart, 3)
            idle_wall_ms = [Math]::Round($idleMs, 3)
            idle_cpu_ms = [Math]::Round(($cpuEnd - $cpuStart), 3)
            working_set_bytes = $working
            private_bytes = $private
        }
        if (-not [NimboWindowProbe]::CloseLab($hwnd, [uint32]$process.Id) -or
            -not $process.WaitForExit(3000) -or $process.ExitCode -ne 0) {
            throw 'Own lab window did not close cleanly.'
        }
        $resources += $sample
    } finally {
        if (-not $process.HasExited) {
            $process.Kill()
            [void]$process.WaitForExit(3000)
        }
        $process.Dispose()
    }
}
Write-Output "Binary SHA-256: $((Get-FileHash -LiteralPath $exe.FullName -Algorithm SHA256).Hash)."
Write-Output "Native window probe: observed; n=$($times.Count); startup_ms=$($times -join ',')."
if ($resources.Count -ne $Samples) { throw 'Incomplete resource evidence.' }
Write-Output "Native resources (hosted Windows, own process only): $($resources | ConvertTo-Json -AsArray -Compress)"
Write-Output 'GPU, energy, disk I/O and browser process tree not measured.'
Write-Output 'Window visible style + responsive internal address only. No pixels, physical input, first paint, or reference hardware.'
