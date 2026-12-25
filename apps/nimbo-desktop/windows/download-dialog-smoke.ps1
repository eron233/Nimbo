#Requires -Version 7.0
# Real Windows browser + original loopback HTTP attachment + native Save dialog.
# Runs only on a dedicated interactive desktop; no existing profile or live site.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/download-dialog",
    [ValidateRange(15,90)][int]$StartupSeconds = 45,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) {
    throw 'An existing Nimbo process is running; no QA input will be sent.'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase

if (-not ('NimboDownloadQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Concurrent;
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
                                seen.AddOrUpdate(path, 1, (_, n) => n + 1);
                                byte[] header = Encoding.ASCII.GetBytes(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n" +
                                    "Content-Disposition: attachment; filename=\"nimbo-fixture.txt\"\r\n" +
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

function Is-OwnedSaveDialog([IntPtr]$Dialog,[IntPtr]$Browser,[int]$OwnerPid) {
    $Dialog -ne [IntPtr]::Zero -and $Dialog -ne $Browser -and
        [NimboDownloadQa.Native]::OwnerPid($Dialog) -eq $OwnerPid -and
        [NimboDownloadQa.Native]::GetWindow($Dialog,4) -eq $Browser -and
        [NimboDownloadQa.Native]::ClassName($Dialog) -ceq '#32770' -and
        [NimboDownloadQa.Native]::Title($Dialog) -ceq 'Salvar download'
}

function Wait-DownloadOffer($Run,[IntPtr]$Browser,[string]$Url) {
    # Offer expiry is 25 seconds on the trusted broker. Do not extend it for QA.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        try {
            $source = Find-Element $Browser "Origem: $Url"
            $choose = Find-Element $Browser 'Escolher destino…' ([Windows.Automation.ControlType]::Button)
            if ($source -and $choose -and $choose.Current.IsEnabled -and -not $choose.Current.IsOffscreen) {
                return $choose
            }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 20)
    throw 'The local attachment did not expose the browser-owned source and Save offer.'
}

function Wait-SaveDialog($Run,[IntPtr]$Browser) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        $dialog = [NimboQa.Native]::GetForegroundWindow()
        if (Is-OwnedSaveDialog $dialog $Browser $Run.Root.Id) { return $dialog }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 5)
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

function Set-SyntheticDestination($Run,[IntPtr]$Browser,[IntPtr]$Dialog,[string]$Path) {
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or
        -not (Is-OwnedSaveDialog $Dialog $Browser $Run.Root.Id)) {
        throw 'Save dialog lost ownership/foreground before selecting destination.'
    }
    # Common Item Dialog file-name host, with the known native Edit ID as a
    # strict fallback. Never type into an arbitrary edit/search field.
    $filenameHost = Find-Element $Dialog 'FileNameControlHost' -Id
    $edit = $null
    if ($filenameHost) {
        $editCondition = [Windows.Automation.PropertyCondition]::new(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Edit)
        $edits = $filenameHost.FindAll([Windows.Automation.TreeScope]::Descendants,$editCondition)
        if ($edits.Count -eq 1) { $edit = $edits.Item(0) }
    }
    if (-not $edit) {
        $edit = Find-Element $Dialog '1001' ([Windows.Automation.ControlType]::Edit) -Id
    }
    if (-not $edit -or $edit.Current.ProcessId -ne $Run.Root.Id -or -not $edit.Current.IsEnabled) {
        throw 'Cannot identify the expected native filename editor; no path entered.'
    }
    $value = $null
    if (-not $edit.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$value) -or
        $value.Current.IsReadOnly) {
        throw 'Native filename editor does not expose writable ValuePattern.'
    }
    $value.SetValue($Path)
    if ($value.Current.Value -cne $Path) { throw 'Native dialog did not retain the exact synthetic destination.' }
    $save = Find-Element $Dialog '1' ([Windows.Automation.ControlType]::Button) -Id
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
        $profile = Join-Path $scratch "profile-$case"
        $folder = (New-Item -ItemType Directory -Path (Join-Path $scratch "files-$case")).FullName
        $target = Join-Path $folder 'user-selected.txt'
        $beforeHash = $null
        if ($case -eq 'existing') {
            [IO.File]::WriteAllText($target,'pre-existing sentinel: do not overwrite')
            $beforeHash = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash
        }
        $url = "http://127.0.0.1:$($fixture.Port)/$case"
        $run = Start-QaProcess $exe @('--profile',$profile,$url) $profile
        $browser = Focus-QaWindow $run -Seconds $StartupSeconds
        $choose = Wait-DownloadOffer $run $browser $url
        if ($fixture.Count("/$case") -ne 1) { throw "Expected exactly one original HTTP request for $case." }
        $initialFiles = @(Get-ChildItem -LiteralPath $folder -Force).Count
        if ($initialFiles -ne $(if ($case -eq 'existing') { 1 } else { 0 })) {
            throw 'A file appeared before explicit consent.'
        }
        if ($case -eq 'reject') {
            $reject = Find-Element $browser 'Recusar' ([Windows.Automation.ControlType]::Button)
            Click-OwnedElement $reject $browser $run.Root.Id
        } else {
            Click-OwnedElement $choose $browser $run.Root.Id
            $dialog = Wait-SaveDialog $run $browser
            if ($case -eq 'cancel') {
                if ([NimboQa.Native]::GetForegroundWindow() -ne $dialog -or
                    -not (Is-OwnedSaveDialog $dialog $browser $run.Root.Id)) {
                    throw 'Save dialog lost ownership before cancellation.'
                }
                [Windows.Forms.SendKeys]::SendWait('{ESC}')
            } else {
                Set-SyntheticDestination $run $browser $dialog $target
            }
            Wait-BrowserReturn $run $browser $dialog
        }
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
                    $pending = Find-Element $browser 'Escolher destino…' ([Windows.Automation.ControlType]::Button)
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
        $result.cases.Add([pscustomobject]@{
            name=$case; status='pass'; requests=$fixture.Count("/$case"); files=$files.Count
            payload_sha256=if ($case -eq 'save') { $expectedHash } else { $null }
            existing_sha256=if ($case -eq 'existing') { $beforeHash } else { $null }
        })
    }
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
        finally {
            $result.finished_utc=[DateTime]::UtcNow.ToString('o')
            $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Evidence 'download-dialog-results.json') -Encoding utf8
            Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
