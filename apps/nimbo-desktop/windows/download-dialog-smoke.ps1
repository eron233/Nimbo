#Requires -Version 7.0
# Real Windows browser + original loopback HTTP attachment + native Save dialog.
# Runs only on a dedicated interactive desktop; no existing profile or live site.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/download-dialog",
    [ValidateRange(15,90)][int]$StartupSeconds = 45,
    [switch]$ExclusiveDesktop,
    # Run the browser inside its AppContainer: the page and its window are in the contained
    # child, the Save dialog and the file write are in the broker. Loopback is exempted only
    # for each case's own container, and the exemption is removed afterwards.
    [switch]$Sandboxed
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) {
    throw 'An existing Nimbo process is running; no QA input will be sent.'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
. "$PSScriptRoot/qa-native-picker.ps1"

if ($Sandboxed) { Remove-Item Env:NIMBO_SEM_ISOLAMENTO -ErrorAction SilentlyContinue }
if (-not ('NimboDownloadQa.Container' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
namespace NimboDownloadQa {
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

# The window and its controls belong to the contained child the broker started.
function Set-QaBrowserProcess($Run) {
    if (-not $Sandboxed) { $Run.Ui = $Run.Root; $Run.UiStart = $Run.RootStart; return }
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
    } while ($clock.Elapsed.TotalSeconds -lt $StartupSeconds)
    throw 'The broker never started the sandboxed browser.'
}

if (-not ('NimboDownloadQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace NimboDownloadQa {
    public static class Native {
        [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr hwnd, uint command);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hwnd, StringBuilder name, int count);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int count);
        [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
        [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
        [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
        [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
        public static uint OwnerPid(IntPtr hwnd) {
            uint pid; GetWindowThreadProcessId(hwnd, out pid); return pid;
        }
        public static string ClassName(IntPtr hwnd) {
            var buffer = new StringBuilder(256); GetClassName(hwnd, buffer, buffer.Capacity); return buffer.ToString();
        }
        public static string Title(IntPtr hwnd) {
            var buffer = new StringBuilder(512); GetWindowText(hwnd, buffer, buffer.Capacity); return buffer.ToString();
        }
        public static IntPtr WindowAt(int x, int y) {
            return GetAncestor(WindowFromPoint(new Point { X=x, Y=y }), 2);
        }
    }

    // A local in-process HTTP fixture; never resolves a hostname, reads a
    // user file, logs headers, or listens on a non-loopback interface.
    public sealed class Fixture : IDisposable {
        private readonly TcpListener listener = new TcpListener(IPAddress.Loopback, 0);
        private readonly ConcurrentDictionary<string,int> seen = new ConcurrentDictionary<string,int>();
        private readonly ConcurrentDictionary<string,long> started = new ConcurrentDictionary<string,long>();
        // Extensionless suggestion makes the strict nonce comparison
        // independent of Explorer's hide-known-extensions preference.
        public readonly string Suggested = "nimbo-qa-" + Guid.NewGuid().ToString("N").Substring(0,12);
        private readonly Task worker;
        private volatile bool stopping;
        public readonly byte[] Payload = Encoding.UTF8.GetBytes("Nimbo synthetic download fixture\n");
        public int Port { get; private set; }
        public Fixture() {
            listener.Start();
            Port = ((IPEndPoint)listener.LocalEndpoint).Port;
            worker = Task.Run(Run);
        }
        public int Count(string path) { int n; return seen.TryGetValue(path, out n) ? n : 0; }
        public double AgeSeconds(string path) {
            long ticks;
            return started.TryGetValue(path, out ticks) ?
                (Stopwatch.GetTimestamp() - ticks) / (double)Stopwatch.Frequency : Double.PositiveInfinity;
        }
        private void Run() {
            while (!stopping) {
                TcpClient client;
                try { client = listener.AcceptTcpClient(); }
                catch (SocketException) when (stopping) { break; }
                catch (ObjectDisposedException) when (stopping) { break; }
                using (client) {
                    client.ReceiveTimeout = 2000;
                    client.SendTimeout = 2000;
                    try {
                        using (NetworkStream stream = client.GetStream())
                        using (var reader = new StreamReader(stream, Encoding.ASCII, false, 1024, true)) {
                            string first = reader.ReadLine();
                            if (first == null) continue;
                            string[] parts = first.Split(' ');
                            string path = parts.Length == 3 && parts[0] == "GET" ? parts[1] : "";
                            for (int i=0; i<64; i++) {
                                string line = reader.ReadLine();
                                if (String.IsNullOrEmpty(line)) break;
                            }
                            bool attachment = path == "/save" || path == "/cancel" ||
                                              path == "/existing" || path == "/reject";
                            if (attachment) {
                                started.TryAdd(path, Stopwatch.GetTimestamp());
                                seen.AddOrUpdate(path, 1, (_, n) => n + 1);
                                byte[] header = Encoding.ASCII.GetBytes(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n" +
                                    "Content-Disposition: attachment; filename=\"" + Suggested + "\"\r\n" +
                                    "Cache-Control: no-store\r\nContent-Length: " + Payload.Length +
                                    "\r\nConnection: close\r\n\r\n");
                                stream.Write(header, 0, header.Length);
                                // The browser may decline without consuming the body.
                                stream.Write(Payload, 0, Payload.Length);
                            } else {
                                byte[] header = Encoding.ASCII.GetBytes("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                                stream.Write(header, 0, header.Length);
                            }
                        }
                    } catch (IOException) {
                        // Declined attachment or closed browser: no retry.
                    }
                }
            }
        }
        public void Dispose() {
            stopping = true;
            listener.Stop();
            if (!worker.Wait(5000)) throw new TimeoutException("HTTP fixture failed to stop.");
        }
    }
}
'@
}

$exe = (Resolve-Path -LiteralPath (Join-Path $Package 'nimbo.exe')).Path
$Evidence = New-QaEvidence $Evidence
$scratch = New-QaScratch
$fixture = $null
$run = $null
$result = [ordered]@{
    schema=1; platform='Windows x64'; status='running'; started_utc=[DateTime]::UtcNow.ToString('o')
    binary_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    cases=[Collections.Generic.List[object]]::new()
}

function Find-Element([IntPtr]$Handle, [string]$Name, $Type = $null, [switch]$Id) {
    $root = [Windows.Automation.AutomationElement]::FromHandle($Handle)
    $property = if ($Id) { [Windows.Automation.AutomationElement]::AutomationIdProperty }
                else { [Windows.Automation.AutomationElement]::NameProperty }
    $condition = [Windows.Automation.PropertyCondition]::new($property, $Name)
    if ($Type) {
        $typeCondition = [Windows.Automation.PropertyCondition]::new(
            [Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
        $condition = [Windows.Automation.AndCondition]::new($condition,$typeCondition)
    }
    $root.FindFirst([Windows.Automation.TreeScope]::Descendants,$condition)
}

function Click-OwnedElement($Element, [IntPtr]$Window, [int]$OwnerPid) {
    if (-not $Element -or -not $Element.Current.IsEnabled -or $Element.Current.IsOffscreen -or
        $Element.Current.ProcessId -ne $OwnerPid -or
        [NimboDownloadQa.Native]::OwnerPid($Window) -ne $OwnerPid -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Window) {
        throw 'The expected owned control is not reachable; refusing input.'
    }
    $point = $Element.GetClickablePoint()
    $x=[int][Math]::Round($point.X); $y=[int][Math]::Round($point.Y)
    if ([NimboDownloadQa.Native]::WindowAt($x,$y) -ne $Window) {
        throw 'The control clickable point belongs to another window.'
    }
    if (-not [NimboDownloadQa.Native]::SetCursorPos($x,$y)) { throw 'Cannot reach controlled UIA point.' }
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Window -or
        [NimboDownloadQa.Native]::WindowAt($x,$y) -ne $Window) {
        throw 'Focus changed before click.'
    }
    [NimboDownloadQa.Native]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [NimboDownloadQa.Native]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}

# AccessKit tree initialization happens before the attachment's consent timer.
function Invoke-QaChromeControl($Run,[IntPtr]$Browser,$Element) {
    if (-not $Element -or -not $Element.Current.IsEnabled -or $Element.Current.IsOffscreen -or
        $Element.Current.ProcessId -ne $Run.Ui.Id -or
        [NimboDownloadQa.Native]::OwnerPid($Browser) -ne $Run.Ui.Id -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
        throw 'Exact chrome control is not safely reachable.'
    }
    $pattern=$null
    if ($Element.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)) {
        ([Windows.Automation.InvokePattern]$pattern).Invoke()
    } else { Click-OwnedElement $Element $Browser $Run.Ui.Id }
}
# Before the first request, prove the original synthetic new-tab window and
# its focused toolbar editor. Do not re-acquire an arbitrary main HWND via
# Send-QaShortcut while a startup window may still be changing.
function Test-QaAttachmentWindow($Run,[IntPtr]$Browser) {
    Assert-QaAlive $Run
    $Browser -ne [IntPtr]::Zero -and
        $Run.Ui.StartTime.ToUniversalTime().Ticks -eq $Run.UiStart -and
        $Run.Ui.MainWindowHandle -eq $Browser -and
        [NimboDownloadQa.Native]::OwnerPid($Browser) -eq $Run.Ui.Id -and
        $Run.Ui.MainWindowTitle -ceq 'Nova aba – Nimbo' -and
        [NimboDownloadQa.Native]::Title($Browser) -ceq 'Nova aba – Nimbo'
}

# Select the final new-tab HWND before any input. An unready or replaced
# startup window never receives focus or keys, even if owned by this process.
# Once latched, the original strict navigation guard remains in effect.
function Wait-QaAttachmentWindow($Run,$CaseResult) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $candidate=[IntPtr]::Zero
    $stable=0
    $observations=0
    $changes=0
    do {
        Assert-QaAlive $Run
        if ($Run.Ui.StartTime.ToUniversalTime().Ticks -ne $Run.UiStart) {
            throw 'Synthetic browser process identity changed during startup.'
        }
        $observations++
        $current=$Run.Ui.MainWindowHandle
        if (Test-QaAttachmentWindow $Run $current) {
            if ($current -eq $candidate) {
                $stable++
            } else {
                if ($candidate -ne [IntPtr]::Zero) { $changes++ }
                $candidate=$current
                $stable=1
            }
            if ($stable -ge 3) {
                $CaseResult.startup_window=[ordered]@{observations=$observations;candidate_changes=$changes;stable_observations=$stable}
                return $candidate
            }
        } else {
            if ($candidate -ne [IntPtr]::Zero) { $changes++ }
            $candidate=[IntPtr]::Zero
            $stable=0
        }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt $StartupSeconds)
    $CaseResult.startup_window=[ordered]@{observations=$observations;candidate_changes=$changes;stable_observations=$stable}
    throw 'No stable exact synthetic new-tab window before navigation; no input sent.'
}

function Test-QaAttachmentAddressFocus($Run,[IntPtr]$Browser) {
    if (-not (Test-QaAttachmentWindow $Run $Browser) -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) { return $false }
    try {
        $focused=[Windows.Automation.AutomationElement]::FocusedElement
        if (-not $focused -or $focused.Current.ProcessId -ne $Run.Ui.Id -or
            $focused.Current.ControlType -ne [Windows.Automation.ControlType]::Edit -or
            -not $focused.Current.HasKeyboardFocus -or -not $focused.Current.IsEnabled -or
            $focused.Current.IsOffscreen) { return $false }
        # Distinguish the toolbar from the central new-tab search field.
        $root=[Windows.Automation.AutomationElement]::FromHandle($Browser)
        $name=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,'☰')
        $kind=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button)
        $condition=[Windows.Automation.AndCondition]::new($name,$kind)
        $items=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
        if ($items.Count -ne 1) { return $false }
        $menu=$items[0].Current
        if ($menu.ProcessId -ne $Run.Ui.Id -or $menu.IsOffscreen -or -not $menu.IsEnabled) { return $false }
        $edit=$focused.Current.BoundingRectangle
        $button=$menu.BoundingRectangle
        return ($edit.Width -gt 0 -and $edit.Height -gt 0 -and $button.Width -gt 0 -and $button.Height -gt 0 -and
            $edit.Left -lt $button.Left -and
            [Math]::Abs(($edit.Top+$edit.Height/2)-($button.Top+$button.Height/2)) -le [Math]::Max($edit.Height,$button.Height)/2)
    } catch [Windows.Automation.ElementNotAvailableException] { return $false }
}

function Start-QaAttachmentNavigation($Run,[IntPtr]$Browser,[string]$Url,$Fixture,[string]$Case) {
    if ($Case -cnotin @('save','cancel','existing','reject') -or
        $Url -cne "http://127.0.0.1:$($Fixture.Port)/$Case" -or
        $Url -cnotmatch '^http://127\.0\.0\.1:[0-9]+/(save|cancel|existing|reject)$' -or
        $Fixture.Count("/$Case") -ne 0) {
        throw 'Refusing non-synthetic or already-requested attachment navigation.'
    }
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $ready=$false
    do {
        Assert-QaAlive $Run
        if ($Run.Ui.MainWindowHandle -ne $Browser -or
            [NimboDownloadQa.Native]::OwnerPid($Browser) -ne $Run.Ui.Id -or
            $Run.Ui.StartTime.ToUniversalTime().Ticks -ne $Run.UiStart) {
            throw 'Original synthetic new-tab HWND changed before any navigation input.'
        }
        if (Test-QaAttachmentWindow $Run $Browser) {
            if ([NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
                $null=[NimboQa.Native]::SetForegroundWindow($Browser)
            }
            if ([NimboQa.Native]::GetForegroundWindow() -eq $Browser) { $ready=$true; break }
        }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt $StartupSeconds)
    if (-not $ready -or -not (Test-QaAttachmentWindow $Run $Browser) -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
        throw 'Exact synthetic new-tab window did not become ready.'
    }
    [Windows.Forms.SendKeys]::SendWait('^l')
    $clock.Restart()
    $addressReady=$false
    do {
        if (-not (Test-QaAttachmentWindow $Run $Browser)) {
            throw 'Navigation window changed before entering the local fixture.'
        }
        if ([NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
            $null=[NimboQa.Native]::SetForegroundWindow($Browser)
        }
        if (Test-QaAttachmentAddressFocus $Run $Browser) { $addressReady=$true; break }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt 8)
    if (-not $addressReady -or -not (Test-QaAttachmentAddressFocus $Run $Browser) -or
        $Fixture.Count("/$Case") -ne 0 -or [NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
        $script:caseDiagnostic=[pscustomobject]@{window_verified=(Test-QaAttachmentWindow $Run $Browser);
            foreground_matches=([NimboQa.Native]::GetForegroundWindow() -eq $Browser);
            address_ready=$addressReady;requests=$Fixture.Count("/$Case")}
        throw 'Could not prove focused owned address editor before URL entry.'
    }
    # Exactly one delivery. Never retry after this request may have started.
    [Windows.Forms.SendKeys]::SendWait($Url+'{ENTER}')
}

function Is-OwnedSaveDialog([IntPtr]$Dialog,[IntPtr]$Browser,[int]$OwnerPid) {
    $Dialog -ne [IntPtr]::Zero -and $Dialog -ne $Browser -and
        [NimboDownloadQa.Native]::OwnerPid($Dialog) -eq $OwnerPid -and
        [NimboDownloadQa.Native]::GetWindow($Dialog,4) -eq $Browser -and
        [NimboDownloadQa.Native]::ClassName($Dialog) -ceq '#32770' -and
        [NimboDownloadQa.Native]::Title($Dialog) -ceq 'Salvar download'
}

# Record only synthetic browser chrome control metadata, never enumerate the
# native file dialog's file listings. This makes AccessKit failures actionable.
function Get-QaOfferDiagnostics($Run,[IntPtr]$Browser,[string]$Url) {
    try {
        if ([NimboDownloadQa.Native]::OwnerPid($Browser) -ne $Run.Ui.Id) {
            return [pscustomobject]@{error='Browser HWND no longer owned'}
        }
        $root = [Windows.Automation.AutomationElement]::FromHandle($Browser)
        $control = [Windows.Automation.PropertyCondition]::new(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::Button)
        $buttons = $root.FindAll([Windows.Automation.TreeScope]::Descendants,$control)
        $details = @(
            for ($i=0; $i -lt [Math]::Min($buttons.Count,40); $i++) {
                $b = $buttons[$i].Current
                [pscustomobject]@{name=$b.Name;enabled=$b.IsEnabled;offscreen=$b.IsOffscreen}
            }
        )
        $source = Find-Element $Browser "Origem: $Url"
        [pscustomobject]@{title=$Run.Ui.MainWindowTitle;button_count=$buttons.Count;source_found=[bool]$source;buttons=$details}
    } catch {
        [pscustomobject]@{error=$_.Exception.Message}
    }
}
function Assert-QaOfferLive($Fixture,[string]$Route) {
    # Start from the original GET, not forward-looking timer guesses. Using
    # 22s is intentionally stricter than the broker's 25s consent window.
    # In particular an existing-destination case must not pass merely because
    # an otherwise accepted Save expired while the automation was delayed.
    if ($Fixture.Count($Route) -ne 1 -or $Fixture.AgeSeconds($Route) -ge 22) {
        throw 'Original attachment offer is missing, repeated or too close to expiry; refusing input.'
    }
}

function Test-DownloadSuggestion($Run,[IntPtr]$Browser,[string]$Suggestion) {
    if ($Suggestion -cnotmatch '^nimbo-qa-[0-9a-f]{12}$' -or
        [NimboDownloadQa.Native]::OwnerPid($Browser) -ne $Run.Ui.Id -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) { return $false }
    $root=[Windows.Automation.AutomationElement]::FromHandle($Browser)
    $condition=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Text)
    $items=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
    $matches=0
    for ($i=0;$i -lt [Math]::Min($items.Count,256);$i++) {
        $c=$items[$i].Current
        if ($c.ProcessId -eq $Run.Ui.Id -and -not $c.IsOffscreen -and
            $c.Name -and $c.Name.StartsWith('Aba: ',[StringComparison]::Ordinal) -and
            $c.Name.EndsWith(" · arquivo sugerido: $Suggestion",[StringComparison]::Ordinal)) { $matches++ }
    }
    return $matches -eq 1
}

function Wait-DownloadOffer($Run,[IntPtr]$Browser,[string]$Url,[string]$RequiredSuggestion='') {
    # Offer expiry is 25 seconds on the trusted broker. Do not extend it for QA.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        try {
            $source = Find-Element $Browser "Origem: $Url"
            $choose = Find-Element $Browser 'Escolher destino…' ([Windows.Automation.ControlType]::Button)
            if ($source -and $choose -and $choose.Current.IsEnabled -and -not $choose.Current.IsOffscreen) {
                if (-not $RequiredSuggestion -or (Test-DownloadSuggestion $Run $Browser $RequiredSuggestion)) { return $choose }
            }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 20)
    $diagnostic = Get-QaOfferDiagnostics $Run $Browser $Url
    if ($RequiredSuggestion) { $diagnostic | Add-Member -NotePropertyName exact_suggestion_required -NotePropertyValue $true -Force }
    $script:caseDiagnostic = $diagnostic
    throw 'The local attachment did not expose the browser-owned source, Save offer or required synthetic suggestion.'
}

function Wait-SaveDialog($Run,[IntPtr]$Browser) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        $dialog = [NimboQa.Native]::GetForegroundWindow()
        if (Is-OwnedSaveDialog $dialog $Browser $Run.Root.Id) { return $dialog }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 8)
    if ($Sandboxed) {
        $front = [NimboQa.Native]::GetForegroundWindow()
        $script:caseDiagnostic = [pscustomobject]@{
            browser = [int64]$Browser; foreground = [int64]$front
            windows = @([NimboDownloadQa.Container]::Windows([uint32[]]@($Run.Root.Id, $Run.Ui.Id)))
        }
        $script:caseDiagnostic.windows | ForEach-Object { Write-Host $_ }
        # What the browser itself says, such as a notice about the broker: its own chrome only.
        try {
            $root = [Windows.Automation.AutomationElement]::FromHandle($Browser)
            $texts = $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
            for ($i = 0; $i -lt [Math]::Min($texts.Count, 80); $i++) {
                $name = $texts[$i].Current.Name
                if ($name) { Write-Host "Browser text: $name" }
            }
        } catch { Write-Host "Browser texts unavailable: $($_.Exception.Message)" }
    }
    throw 'The expected owned native Save dialog did not open.'
}

function Wait-BrowserReturn($Run,[IntPtr]$Browser,[IntPtr]$Dialog) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        if ([NimboQa.Native]::GetForegroundWindow() -eq $Browser -and
            -not (Is-OwnedSaveDialog $Dialog $Browser $Run.Root.Id)) { return }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 8)
    # Do not accept an unexpected overwrite modal or another process's window.
    throw 'Save dialog did not close back to the owned browser; no further input sent.'
}

# The unique nonce-bearing suggestion was prefilled by IFileDialog. Require
# exactly one writable visible Edit with that value, never a generic field ID.
function Find-QaPrefilledFilename($Run,[IntPtr]$Dialog,[string]$Suggestion) {
    $root=[Windows.Automation.AutomationElement]::FromHandle($Dialog)
    $condition=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Edit)
    $elements=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
    $matches=@(
        for ($i=0;$i -lt $elements.Count;$i++) {
            try {
                $element=$elements[$i];$c=$element.Current;$pattern=$null
                if ($c.ProcessId -eq $Run.Root.Id -and $c.IsEnabled -and -not $c.IsOffscreen -and
                    $element.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$pattern)) {
                    $value=[Windows.Automation.ValuePattern]$pattern
                    if (-not $value.Current.IsReadOnly -and $value.Current.Value -ceq $Suggestion) { $element }
                }
            } catch [Windows.Automation.ElementNotAvailableException] { }
        }
    )
    if ($matches.Count -eq 1) { return $matches[0] }
    return $null
}
function Get-QaPickerMetadata($Run,[IntPtr]$Browser,[IntPtr]$Dialog,[string]$Suggestion) {
    if (-not (Is-OwnedSaveDialog $Dialog $Browser $Run.Root.Id)) { return @{owned=$false} }
    $root=[Windows.Automation.AutomationElement]::FromHandle($Dialog)
    $controls=@(
        foreach ($type in @([Windows.Automation.ControlType]::Edit,[Windows.Automation.ControlType]::ComboBox,[Windows.Automation.ControlType]::Button)) {
            $condition=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,$type)
            $elements=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
            for ($i=0;$i -lt [Math]::Min($elements.Count,30);$i++) {
                try {
                    $element=$elements[$i];$c=$element.Current;$matches=$false;$pattern=$null
                    if ($type -eq [Windows.Automation.ControlType]::Edit -and $element.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$pattern)) {
                        $matches=(([Windows.Automation.ValuePattern]$pattern).Current.Value -ceq $Suggestion)
                    }
                    [pscustomobject]@{type=$c.ControlType.ProgrammaticName;id=$c.AutomationId;class=$c.ClassName;enabled=$c.IsEnabled;offscreen=$c.IsOffscreen;owned=($c.ProcessId -eq $Run.Root.Id);matches_prefill=$matches}
                } catch [Windows.Automation.ElementNotAvailableException] { }
            }
        }
    )
    # Names, paths, and values of file list controls are never logged.
    [pscustomobject]@{owned=$true;controls=$controls}
}

function Set-SyntheticDestination($Run,[IntPtr]$Browser,[IntPtr]$Dialog,[string]$Path,[string]$Folder,$Fixture,[string]$Route) {
    $folderPath = (Resolve-Path -LiteralPath $Folder).Path
    if (($folderPath -cne [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($Path))) -or
        [IO.Path]::GetFileName($Path) -cne 'user-selected.txt' -or
        [IO.Path]::GetDirectoryName($folderPath) -cne (Resolve-Path -LiteralPath $scratch).Path) {
        throw 'Refusing to enter a destination outside the exact synthetic case folder.'
    }
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $suggestion=$Fixture.Suggested
    $edit=$null;$save=$null
    do {
        Assert-QaOfferLive $Fixture $Route
        if ([NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or -not (Is-OwnedSaveDialog $Dialog $Browser $Run.Root.Id)) {
            throw 'Save dialog lost ownership before path entry.'
        }
        $edit=Find-QaPrefilledFilename $Run $Dialog $suggestion
        $save=Find-Element $Dialog '1' ([Windows.Automation.ControlType]::Button) -Id
        if (-not $save) {
            $candidates=@(
                foreach ($name in @('Save','Salvar')) {
                    $button=Find-Element $Dialog $name ([Windows.Automation.ControlType]::Button)
                    if ($button -and $button.Current.ProcessId -eq $Run.Root.Id -and $button.Current.IsEnabled -and -not $button.Current.IsOffscreen) { $button }
                }
            )
            if ($candidates.Count -eq 1) { $save=$candidates[0] }
        }
        if (-not $edit -or -not $save) {
            $native=Find-QaNativePickerControls $Dialog $Run.Root.Id 'Save' $suggestion
            if ($native) { $edit=$native.edit; $save=$native.button }
        }
        if ($edit -and $save -and $save.Current.ProcessId -eq $Run.Root.Id -and $save.Current.IsEnabled -and -not $save.Current.IsOffscreen) { break }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 5)
    if (-not $edit -or -not $save -or $edit.Current.ProcessId -ne $Run.Root.Id -or
        -not $edit.Current.IsEnabled -or $edit.Current.IsOffscreen -or
        $save.Current.ProcessId -ne $Run.Root.Id -or -not $save.Current.IsEnabled -or $save.Current.IsOffscreen) {
        $script:caseDiagnostic=Get-QaPickerMetadata $Run $Browser $Dialog $suggestion
        if ([NimboPickerQa.Native]::OwnedDialog($Dialog,$Browser,$Run.Root.Id,'Salvar download')) {
            $raw=@([NimboPickerQa.Native]::Find($Dialog,$Run.Root.Id,'Save',$suggestion))
            $script:caseDiagnostic | Add-Member -NotePropertyName raw_pair -NotePropertyValue ($raw.Count -eq 2) -Force
            $script:caseDiagnostic | Add-Member -NotePropertyName native_controls -NotePropertyValue @([NimboPickerQa.Native]::Inventory($Dialog,$Run.Root.Id,$suggestion)) -Force
            $guard={ Assert-QaOfferLive $Fixture $Route }
            if (Set-QaNativePickerFixture $Dialog $Browser $Run.Root.Id 'Salvar download' 'Save' $Path $suggestion @($suggestion) $guard) { return }
        }
        throw 'Unique prefilled filename editor and exact native Save button not identified; no path entered.'
    }
    Assert-QaOfferLive $Fixture $Route
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or
        -not (Is-OwnedSaveDialog $Dialog $Browser $Run.Root.Id)) {
        throw 'Save dialog lost ownership before entering path.'
    }
    $value = [Windows.Automation.ValuePattern]$edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    if ($value.Current.IsReadOnly -or $value.Current.Value -cne $suggestion) { throw 'Verified prefilled filename changed before path entry.' }
    $value.SetValue($Path)
    if ($value.Current.Value -cne $Path) { throw 'Native dialog did not retain the exact synthetic destination.' }
    Assert-QaOfferLive $Fixture $Route
    Click-OwnedElement $save $Dialog $Run.Root.Id
}

function Wait-Notice($Run,[IntPtr]$Browser,[string]$Text) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        try {
            if (Find-Element $Browser $Text) { return }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 8)
    throw "Browser did not display expected completion or rejection notice: $Text"
}

try {
    $fixture = [NimboDownloadQa.Fixture]::new()
    $expectedHash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($fixture.Payload))
    foreach ($case in @('save','cancel','existing','reject')) {
        $caseResult=[ordered]@{name=$case;status='running';stage='prepare';requests=0}
        $script:caseDiagnostic=$null
        $run=$null
        $folder=$null
        $exemptSid=$null
        $browser=[IntPtr]::Zero
        try {
            if (Get-Process nimbo -ErrorAction SilentlyContinue) {
                throw 'An earlier case left a browser process; refusing any additional GUI input.'
            }
            $profile = Join-Path $scratch "profile-$case"
            $folder = (New-Item -ItemType Directory -Path (Join-Path $scratch "files-$case")).FullName
            $target = Join-Path $folder 'user-selected.txt'
            $beforeHash = $null
            if ($case -eq 'existing') {
                [IO.File]::WriteAllText($target,'pre-existing sentinel: do not overwrite')
                $beforeHash = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash
            }
            $url = "http://127.0.0.1:$($fixture.Port)/$case"
            New-Item -ItemType Directory -Path $profile | Out-Null
            [IO.File]::WriteAllText((Join-Path $profile 'settings.json'),'{"show_bookmarks_bar":false,"restore_session":false}',[Text.UTF8Encoding]::new($false))
            if ($Sandboxed) {
                $exemptSid = [NimboDownloadQa.Container]::Sid([NimboDownloadQa.Container]::Name($profile))
                Set-QaLoopbackExemption $exemptSid
                $caseResult.sandboxed = $true
            }
            $run = Start-QaProcess $exe @('--profile',$profile,'nimbo://newtab') $profile
            Set-QaBrowserProcess $run
            $caseResult.stage='wait-stable-new-tab-window'
            $browser = Wait-QaAttachmentWindow $run $caseResult
            $caseResult.stage='navigate-local-attachment'
            Start-QaAttachmentNavigation $run $browser $url $fixture $case
            $caseResult.stage='wait-offer'
            $requiredSuggestion=if ($case -cin @('save','existing')) { $fixture.Suggested } else { '' }
            $choose = Wait-DownloadOffer $run $browser $url $requiredSuggestion
            if ($requiredSuggestion) { $caseResult.chrome_suggestion_verified=$true }
            Assert-QaOfferLive $fixture "/$case"
            if ($fixture.Count("/$case") -ne 1) { throw "Expected exactly one original HTTP request for $case." }
            $initialFiles = @(Get-ChildItem -LiteralPath $folder -Force).Count
            if ($initialFiles -ne $(if ($case -eq 'existing') { 1 } else { 0 })) {
                throw 'A file appeared before explicit consent.'
            }
            $caseResult.stage='consent'
            if ($case -eq 'reject') {
                Assert-QaOfferLive $fixture "/$case"
                $reject = Find-Element $browser 'Recusar' ([Windows.Automation.ControlType]::Button)
                Invoke-QaChromeControl $run $browser $reject
            } else {
                Assert-QaOfferLive $fixture "/$case"
                Invoke-QaChromeControl $run $browser $choose
                $dialog = Wait-SaveDialog $run $browser
                if ($case -eq 'cancel') {
                    Assert-QaOfferLive $fixture "/$case"
                    if ([NimboQa.Native]::GetForegroundWindow() -ne $dialog -or
                        -not (Is-OwnedSaveDialog $dialog $browser $run.Root.Id)) {
                        throw 'Save dialog lost ownership before cancellation.'
                    }
                    [Windows.Forms.SendKeys]::SendWait('{ESC}')
                } else {
                    Set-SyntheticDestination $run $browser $dialog $target $folder $fixture "/$case"
                }
                Wait-BrowserReturn $run $browser $dialog
            }
            $caseResult.stage='verify-result'
            switch ($case) {
                'save' {
                    Wait-Notice $run $browser "Arquivo salvo ($($fixture.Payload.Length) bytes)."
                    if (-not (Test-Path -LiteralPath $target -PathType Leaf) -or
                        (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -cne $expectedHash) {
                        throw 'Saved bytes differ from the original response.'
                    }
                    $motw = Get-Content -LiteralPath $target -Stream Zone.Identifier -Raw
                    if ($motw -notmatch '(?m)^ZoneId=3\s*$') { throw 'Saved response lacks Internet Zone mark.' }
                }
                'existing' {
                    Wait-Notice $run $browser 'Destino inválido, já existente ou oferta expirada. Nenhum arquivo foi substituído.'
                    if ((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -cne $beforeHash) {
                        throw 'The pre-existing synthetic destination was replaced.'
                    }
                }
                default {
                    # Require the offer itself to have disappeared before closing.
                    $clock = [Diagnostics.Stopwatch]::StartNew()
                    do {
                        Assert-QaAlive $run
                        $pending=$null
                        try { $pending = Find-Element $browser 'Escolher destino…' ([Windows.Automation.ControlType]::Button) }
                        catch [Windows.Automation.ElementNotAvailableException] { }
                        if (-not $pending) { break }
                        Start-Sleep -Milliseconds 100
                    } while ($clock.Elapsed.TotalSeconds -lt 5)
                    if ($pending) { throw 'The declined attachment offer was not removed.' }
                }
            }
            try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
            $files = @(Get-ChildItem -LiteralPath $folder -Force)
            $expectedFiles = if ($case -in @('save','existing')) { 1 } else { 0 }
            if ($files.Count -ne $expectedFiles -or $fixture.Count("/$case") -ne 1) {
                throw "Unexpected extra file, incomplete staging file or repeated network request for $case."
            }
            $caseResult.status='pass'
            $caseResult.stage='complete'
            $caseResult.files=$files.Count
            $caseResult.payload_sha256=if ($case -eq 'save') { $expectedHash } else { $null }
            $caseResult.existing_sha256=if ($case -eq 'existing') { $beforeHash } else { $null }
        } catch {
            $caseResult.status='fail'
            $caseResult.error=$_.Exception.Message
            if ($script:caseDiagnostic) { $caseResult.uia=$script:caseDiagnostic }
            Write-Warning "Download GUI case $case failed at $($caseResult.stage): $($caseResult.error)"
        } finally {
            try {
                if ($run) {
                    $run.Root.Refresh()
                    $owner=$browser
                    $modal=[NimboQa.Native]::GetForegroundWindow()
                    if ($owner -ne [IntPtr]::Zero -and (Is-OwnedSaveDialog $modal $owner $run.Root.Id)) {
                        [Windows.Forms.SendKeys]::SendWait('{ESC}')
                    }
                    Close-QaProcess $run -RequireCleanExit
                }
            } catch {
                $caseResult.status='fail'
                $caseResult.cleanup_error=$_.Exception.Message
            } finally {
                $run=$null
                if ($exemptSid) {
                    try { Set-QaLoopbackExemption $exemptSid -Remove }
                    catch { $caseResult.status='fail'; $caseResult.cleanup_error=$_.Exception.Message }
                }
                $caseResult.requests=$fixture.Count("/$case")
                $result.cases.Add([pscustomobject]$caseResult)
            }
        }
    }
    $failed=@($result.cases | Where-Object status -ne 'pass')
    if ($failed.Count) { throw "Download GUI cases not fully successful: $($failed.name -join ', ')" }
    $result.status='pass'
    'ok: browser-owned local download Save, native cancellation, no overwrite, explicit refusal and one request per transfer'
} catch {
    $result.status='fail'; $result.error=$_.Exception.Message
    throw
} finally {
    try {
        if ($run) { Close-QaProcess $run }
    } finally {
        try { if ($fixture) { $fixture.Dispose() } }
        catch { $result.status='fail'; $result.cleanup_error=$_.Exception.Message; throw }
        finally {
            try {
                $result.finished_utc=[DateTime]::UtcNow.ToString('o')
                $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Evidence 'download-dialog-results.json') -Encoding utf8
            } finally { Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue }
        }
    }
}
