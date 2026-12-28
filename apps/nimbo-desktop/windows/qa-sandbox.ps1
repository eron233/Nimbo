#Requires -Version 7.0
# Shared by the sandboxed Windows QA: the AppContainer the browser derives for a profile,
# loopback exemption for that container only, and the contained browser process.
if (-not ('NimboSandboxQa.Container' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
namespace NimboSandboxQa {
    public static class Container {
        [DllImport("userenv.dll", CharSet=CharSet.Unicode)] static extern int DeriveAppContainerSidFromAppContainerName(string name, out IntPtr sid);
        [DllImport("advapi32.dll", CharSet=CharSet.Unicode)] static extern bool ConvertSidToStringSid(IntPtr sid, out IntPtr text);
        [DllImport("advapi32.dll")] static extern IntPtr FreeSid(IntPtr sid);
        [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr memory);
        // The same name the browser derives for a profile folder (sandbox.rs, profile_hash).
        public static string Name(string profile) {
            var key = new StringBuilder();
            foreach (char c in System.IO.Path.GetFullPath(profile)) {
                key.Append(c >= 'A' && c <= 'Z' ? (char)(c + 32) : c == '/' ? '\\' : c);
            }
            string text = key.ToString().TrimEnd('\\');
            ulong hash = 0xcbf29ce484222325UL;
            foreach (char c in text) {
                foreach (byte b in BitConverter.GetBytes((ushort)c)) { hash ^= b; hash *= 0x100000001b3UL; }
            }
            return "Nimbo.Perfil." + hash.ToString("x16");
        }
        delegate bool WindowProc(IntPtr hwnd, IntPtr data);
        [DllImport("user32.dll")] static extern bool EnumWindows(WindowProc proc, IntPtr data);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
        [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int count);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder text, int count);
        // Top-level windows of the given processes, for a failure report: never their contents.
        public static string[] Windows(uint[] pids) {
            var rows = new System.Collections.Generic.List<string>();
            IntPtr front = GetForegroundWindow();
            EnumWindows((h, d) => {
                uint pid; GetWindowThreadProcessId(h, out pid);
                if (Array.IndexOf(pids, pid) < 0) return true;
                var title = new StringBuilder(256); GetWindowText(h, title, title.Capacity);
                var kind = new StringBuilder(128); GetClassName(h, kind, kind.Capacity);
                IntPtr owner = GetWindow(h, 4); uint ownerPid = 0;
                if (owner != IntPtr.Zero) GetWindowThreadProcessId(owner, out ownerPid);
                rows.Add(String.Format("pid={0} hwnd={1} class={2} title='{3}' visible={4} owner={5} ownerPid={6} foreground={7}",
                    pid, h, kind, title, IsWindowVisible(h), owner, ownerPid, h == front));
                return rows.Count < 40;
            }, IntPtr.Zero);
            return rows.ToArray();
        }
        public static string Sid(string name) {
            IntPtr sid;
            int result = DeriveAppContainerSidFromAppContainerName(name, out sid);
            if (result != 0) throw new InvalidOperationException("Cannot derive the container SID: " + result);
            try {
                IntPtr text;
                if (!ConvertSidToStringSid(sid, out text)) throw new InvalidOperationException("Cannot format the container SID.");
                try { return Marshal.PtrToStringUni(text); } finally { LocalFree(text); }
            } finally { FreeSid(sid); }
        }
    }
}
'@
}

function Set-QaLoopbackExemption([string]$Sid, [switch]$Remove) {
    $flag = if ($Remove) { '-d' } else { '-a' }
    $output = & CheckNetIsolation.exe LoopbackExempt $flag "-p=$Sid" 2>&1
    if ($LASTEXITCODE -ne 0) { throw "CheckNetIsolation failed: $output" }
}

# The window and its controls belong to the contained child the broker started. Records it
# as the run's Ui and tells the picker checks that the browser and its dialogs differ.
function Set-QaSandboxedBrowser($Run, [int]$Seconds = 45) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($Run.Root.Id) AND Name='nimbo.exe'")
        if ($children.Count -eq 1) {
            $child = [Diagnostics.Process]::GetProcessById([int]$children[0].ProcessId)
            $start = $child.StartTime.ToUniversalTime().Ticks
            if ($start -lt $Run.RootStart) { throw 'The browser process predates its broker.' }
            $Run.Ui = $child
            $Run.UiStart = $start
            $Run.Known[$child.Id] = $start
            [NimboPickerQa.Native]::BrowserPid = [uint32]$child.Id
            return
        }
        if ($children.Count -gt 1) { throw 'The broker started more than one browser.' }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $Seconds)
    throw 'The broker never started the sandboxed browser.'
}

# The loopback fixture is reachable from a container only while it is exempted.
function Get-QaProfileContainerSid([string]$Profile) {
    [NimboSandboxQa.Container]::Sid([NimboSandboxQa.Container]::Name($Profile))
}
