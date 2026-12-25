#Requires -Version 7.0
# Exercise the real history importer button and native cancellation; never select
# data from an existing Chrome profile or send keyboard input to an unknown window.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/import-dialog",
    [ValidateRange(10,90)][int]$TimeoutSeconds = 30,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running; no QA input will be sent.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
if (-not ('NimboImportQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
namespace NimboImportQa {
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
            return GetAncestor(WindowFromPoint(new Point { X=x, Y=y }), 2); // GA_ROOT
        }
    }
}
'@
}

$exe = (Resolve-Path -LiteralPath (Join-Path $Package 'nimbo.exe')).Path
$Evidence = New-QaEvidence $Evidence
$scratch = New-QaScratch
$profile = Join-Path $scratch 'profile'
$private = Join-Path $scratch 'private-profile'
$run = $null
$buttonName = 'Importar histórico do Chrome (JSON)'
$dialogTitle = 'Importar histórico do Chrome'
$result = [ordered]@{
    schema=1; platform='Windows x64'; status='running'; started_utc=[DateTime]::UtcNow.ToString('o')
    binary_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    checks=[Collections.Generic.List[object]]::new()
}

function Get-Importer([IntPtr]$Handle) {
    $root = [Windows.Automation.AutomationElement]::FromHandle($Handle)
    $nameCondition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $buttonName)
    $typeCondition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
    $condition = [Windows.Automation.AndCondition]::new($nameCondition,$typeCondition)
    return $root.FindFirst([Windows.Automation.TreeScope]::Descendants,$condition)
}

function Wait-Settings($Run) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        $Run.Root.Refresh()
        if ($Run.Root.MainWindowTitle -like 'Configurações*' -and $Run.Root.MainWindowHandle -ne [IntPtr]::Zero) {
            return Focus-QaWindow $Run
        }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw 'The real Configurações window was not displayed.'
}

function Is-OwnedDialog([IntPtr]$Dialog, [IntPtr]$Browser, [int]$PidValue) {
    return $Dialog -ne [IntPtr]::Zero -and $Dialog -ne $Browser -and
        [NimboImportQa.Native]::OwnerPid($Dialog) -eq $PidValue -and
        [NimboImportQa.Native]::GetWindow($Dialog,4) -eq $Browser -and # GW_OWNER
        [NimboImportQa.Native]::ClassName($Dialog) -ceq '#32770' -and
        [NimboImportQa.Native]::Title($Dialog) -ceq $dialogTitle
}

function Get-HistoryFingerprint([string]$ProfilePath) {
    $path = Join-Path $ProfilePath 'history.jsonl'
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    }
    return 'absent'
}

try {
    $run = Start-QaProcess $exe @('--profile',$profile,'nimbo://settings') $profile
    $window = Wait-Settings $run
    $before = Get-HistoryFingerprint $profile
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $button = $null
    do {
        try { $button = Get-Importer $window } catch [Windows.Automation.ElementNotAvailableException] { $button=$null }
        if ($button -and $button.Current.IsEnabled -and -not $button.Current.IsOffscreen) { break }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not $button -or -not $button.Current.IsEnabled -or $button.Current.IsOffscreen) {
        throw 'The history import button is missing, disabled or outside the viewport.'
    }

    # The button is identified through AccessKit/UIA, not hard-coded screen
    # coordinates. InvokePattern could block while the provider opens its modal
    # dialog; click the UIA clickable point only if it lies on the owned window.
    $point = $button.GetClickablePoint()
    $x=[int][Math]::Round($point.X); $y=[int][Math]::Round($point.Y)
    if ([NimboQa.Native]::GetForegroundWindow() -ne $window -or
        [NimboImportQa.Native]::WindowAt($x,$y) -ne $window) {
        throw 'Import button is not in the reachable foreground browser window.'
    }
    if (-not [NimboImportQa.Native]::SetCursorPos($x,$y)) { throw 'Cannot reach the UI Automation import button.' }
    [NimboImportQa.Native]::mouse_event(2,0,0,0,[UIntPtr]::Zero) # MOUSEEVENTF_LEFTDOWN
    [NimboImportQa.Native]::mouse_event(4,0,0,0,[UIntPtr]::Zero) # MOUSEEVENTF_LEFTUP
    $clock.Restart()
    $dialog = [IntPtr]::Zero
    do {
        Assert-QaAlive $run
        $candidate = [NimboQa.Native]::GetForegroundWindow()
        if (Is-OwnedDialog $candidate $window $run.Root.Id) { $dialog=$candidate; break }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if ($dialog -eq [IntPtr]::Zero) { throw 'No expected owned Win32 history import dialog opened.' }
    $result.checks.Add([pscustomobject]@{name='opened-native-import-dialog';status='pass';class='#32770';title=$dialogTitle})
    # Verify again immediately before sending Escape. Nothing is typed into a
    # file picker, no file path is read and no screenshot of file listings taken.
    if ([NimboQa.Native]::GetForegroundWindow() -ne $dialog -or -not (Is-OwnedDialog $dialog $window $run.Root.Id)) {
        throw 'The expected history import dialog lost focus; refusing to send Escape.'
    }
    [Windows.Forms.SendKeys]::SendWait('{ESC}')
    $clock.Restart()
    do {
        Assert-QaAlive $run
        if ([NimboQa.Native]::GetForegroundWindow() -eq $window -and
            -not (Is-OwnedDialog $dialog $window $run.Root.Id)) { break }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if ([NimboQa.Native]::GetForegroundWindow() -ne $window -or (Is-OwnedDialog $dialog $window $run.Root.Id)) {
        throw 'The history picker did not cancel and return to Configurações.'
    }
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
    if ((Get-HistoryFingerprint $profile) -ne $before) { throw 'History was changed despite cancellation.' }
    $result.checks.Add([pscustomobject]@{name='cancelled-with-no-history-write';status='pass'})

    # A separate private profile must not offer an enabled history import.
    $run = Start-QaProcess $exe @('--profile',$private,'--private','nimbo://settings') $private
    $window = Wait-Settings $run
    $clock.Restart()
    do {
        # Query the actual accessibility tree repeatedly to allow AccessKit to
        # activate; require a settings-page control, not merely the tab title.
        $root = [Windows.Automation.AutomationElement]::FromHandle($window)
        $settingsName = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Bloquear anúncios e rastreadores')
        $settings = $root.FindFirst([Windows.Automation.TreeScope]::Descendants,$settingsName)
        if ($settings) { break }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not $settings) { throw 'Cannot validate private settings accessibility tree.' }
    $button = Get-Importer $window
    if ($button -and $button.Current.IsEnabled) { throw 'Private window permits history import.' }
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
    if (Test-Path -LiteralPath $private) { throw 'Opening private settings created a persistent profile.' }
    $result.checks.Add([pscustomobject]@{name='private-import-unavailable';status='pass'})
    $result.status='pass'
    'ok: native history picker opens and cancels without data mutation; private import unavailable'
} catch {
    $result.status='fail'; $result.error=$_.Exception.Message
    throw
} finally {
    try { if ($run) { Close-QaProcess $run } } finally {
        $result.finished_utc=[DateTime]::UtcNow.ToString('o')
        $result | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Evidence 'import-dialog-results.json') -Encoding utf8
        Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    }
}
