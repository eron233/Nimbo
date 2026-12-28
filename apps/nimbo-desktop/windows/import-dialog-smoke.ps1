#Requires -Version 7.0
# Exercise real native imports, cancellation and private settings with synthetic
# fixtures only. Never select data from an existing browser or send input to an unknown window.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/import-dialog",
    [ValidateRange(10,90)][int]$TimeoutSeconds = 30,
    [switch]$ExclusiveDesktop,
    # Run the browser inside its AppContainer: Settings is drawn by the contained child, the
    # Open dialog is the broker's, which reads the file and hands its bytes over.
    [switch]$Sandboxed
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running; no QA input will be sent.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
. "$PSScriptRoot/qa-native-picker.ps1"
. "$PSScriptRoot/qa-sandbox.ps1"
if ($Sandboxed) { Remove-Item Env:NIMBO_SEM_ISOLAMENTO -ErrorAction SilentlyContinue }

function Start-QaBrowser([string[]]$Arguments, [string]$Profile) {
    $run = Start-QaProcess $exe $Arguments $Profile
    if ($Sandboxed) { Set-QaSandboxedBrowser $run $TimeoutSeconds }
    else { $run.Ui = $run.Root; $run.UiStart = $run.RootStart }
    return $run
}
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
    schema=2; platform='Windows x64'; status='running'; started_utc=[DateTime]::UtcNow.ToString('o')
    binary_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    checks=[Collections.Generic.List[object]]::new()
}

function Get-Importer([IntPtr]$Handle, [string]$Name=$buttonName) {
    $root = [Windows.Automation.AutomationElement]::FromHandle($Handle)
    $nameCondition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $Name)
    $typeCondition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
    $condition = [Windows.Automation.AndCondition]::new($nameCondition,$typeCondition)
    return $root.FindFirst([Windows.Automation.TreeScope]::Descendants,$condition)
}

function Wait-Settings($Run) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        $Run.Ui.Refresh()
        if ($Run.Ui.MainWindowTitle -like 'Configurações*' -and $Run.Ui.MainWindowHandle -ne [IntPtr]::Zero) {
            return Focus-QaWindow $Run
        }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw 'The real Configurações window was not displayed.'
}

function Is-OwnedDialog([IntPtr]$Dialog, [IntPtr]$Browser, [int]$PidValue, [string]$Title=$dialogTitle) {
    return $Dialog -ne [IntPtr]::Zero -and $Dialog -ne $Browser -and
        [NimboImportQa.Native]::OwnerPid($Dialog) -eq $PidValue -and
        [NimboImportQa.Native]::GetWindow($Dialog,4) -eq $Browser -and # GW_OWNER
        [NimboImportQa.Native]::ClassName($Dialog) -ceq '#32770' -and
        [NimboImportQa.Native]::Title($Dialog) -ceq $Title
}

function Get-HistoryFingerprint([string]$ProfilePath) {
    $path = Join-Path $ProfilePath 'history.jsonl'
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    }
    return 'absent'
}

function Save-QaPickerDiagnostic($Run, [IntPtr]$Window, [string]$TargetName) {
    # Capture ONLY the verified synthetic browser Settings window, never the
    # file picker or the surrounding desktop. No user profile was opened.
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Window -or
        [NimboImportQa.Native]::OwnerPid($Window) -ne $Run.Ui.Id -or
        [NimboImportQa.Native]::Title($Window) -notlike 'Configurações*') { return }
    $names=@('Importar favoritos do Chrome e do Edge','Importar favoritos de um arquivo HTML',
             'Importar histórico do Chrome (JSON)','Exportar favoritos (HTML)','Exportar histórico (JSON)')
    $controls=[Collections.Generic.List[object]]::new()
    foreach ($name in $names) {
        try {
            $element=Get-Importer $Window $name
            if ($element) {
                $controls.Add([pscustomobject]@{name=$name;present=$true;enabled=$element.Current.IsEnabled;offscreen=$element.Current.IsOffscreen})
            } else { $controls.Add([pscustomobject]@{name=$name;present=$false}) }
        } catch {
            $controls.Add([pscustomobject]@{name=$name;present=$false;uia_error=$_.Exception.GetType().Name})
        }
    }
    $result.checks.Add([pscustomobject]@{name='picker-control-diagnostic';status='fail';requested=$TargetName;controls=$controls})
    try {
        $rect=Get-QaWindowRect $Run
        if (-not $rect) { return }
        $image=[Drawing.Bitmap]::new($rect.Width,$rect.Height)
        $graphics=[Drawing.Graphics]::FromImage($image)
        try {
            if ([NimboQa.Native]::GetForegroundWindow() -ne $Window) { return }
            $graphics.CopyFromScreen($rect.Location,[Drawing.Point]::Empty,$rect.Size)
            if ([NimboQa.Native]::GetForegroundWindow() -eq $Window -and
                [NimboImportQa.Native]::Title($Window) -like 'Configurações*') {
                $image.Save((Join-Path $Evidence 'settings-picker-failure.png'),[Drawing.Imaging.ImageFormat]::Png)
            }
        } finally { $graphics.Dispose(); $image.Dispose() }
    } catch {
        # A diagnostics problem cannot turn a failed accessibility test green.
        $result.checks.Add([pscustomobject]@{name='settings-screenshot';status='unavailable';error_type=$_.Exception.GetType().Name})
    }
}

function Open-QaPicker($Run, [IntPtr]$Window, [string]$Name, [string]$Title, [switch]$AccessibilityInvoke) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $button = $null
    do {
        try { $button = Get-Importer $Window $Name } catch [Windows.Automation.ElementNotAvailableException] { $button=$null }
        if ($button -and $button.Current.IsEnabled -and -not $button.Current.IsOffscreen) { break }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not $button -or -not $button.Current.IsEnabled -or $button.Current.IsOffscreen) {
        Save-QaPickerDiagnostic $Run $Window $Name
        $reason = if (-not $button) { 'not exposed in UI Automation' }
                  elseif (-not $button.Current.IsEnabled) { 'disabled' }
                  else { 'outside the viewport' }
        throw "The import button '$Name' is $reason."
    }
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Window -or
        [NimboImportQa.Native]::OwnerPid($Window) -ne $Run.Ui.Id -or
        [NimboImportQa.Native]::Title($Window) -notlike 'Configurações*') {
        throw 'The exact Settings window is no longer foreground.'
    }
    if ($AccessibilityInvoke) {
        # The first physical click and cancel already passed on the Windows
        # runner, but the immediate second physical click did not launch a
        # dialog. Exercise the actual accessibility activation on reopen:
        # accesskit_winit 0.34.3 WinitActionHandler::do_action sends an
        # ActionRequested event through EventLoopProxy, not a synchronous
        # modal-show call. No coordinate fallback, retries or direct command.
        $invoke=[Windows.Automation.InvokePattern]$button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
        if ($button.Current.Name -cne $Name -or -not $button.Current.IsEnabled -or
            [NimboQa.Native]::GetForegroundWindow() -ne $Window) {
            throw 'The intended enabled Settings button changed before its accessibility action.'
        }
        $invoke.Invoke()
    } else {
        # The initial opening tests the actual physical activation, using only
        # the exact enabled button's UIA clickable point and owned HWND.
        $point=$button.GetClickablePoint()
        $x=[int][Math]::Round($point.X);$y=[int][Math]::Round($point.Y)
        if ([NimboImportQa.Native]::WindowAt($x,$y) -ne $Window -or
            [NimboQa.Native]::GetForegroundWindow() -ne $Window) {
            throw 'Import button is not in the reachable foreground browser window.'
        }
        if (-not [NimboImportQa.Native]::SetCursorPos($x,$y)) { throw 'Cannot reach the UI Automation import button.' }
        [NimboImportQa.Native]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
        [NimboImportQa.Native]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
    }
    $clock.Restart()
    do {
        Assert-QaAlive $Run
        $candidate = [NimboQa.Native]::GetForegroundWindow()
        if (Is-OwnedDialog $candidate $Window $Run.Root.Id $Title) { return $candidate }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    $foreground=[NimboQa.Native]::GetForegroundWindow()
    $sameProcess=$foreground -ne [IntPtr]::Zero -and [NimboImportQa.Native]::OwnerPid($foreground) -eq $Run.Root.Id
    # Record only this synthetic Nimbo process's foreground window metadata.
    # Never inspect or screenshot another application or a file listing.
    $detail=[ordered]@{name='picker-open-timeout';status='fail';requested=$Title;activation=$(if ($AccessibilityInvoke){'accessibility-invoke'}else{'physical-click'});foreground_owned=$sameProcess}
    if ($sameProcess) {
        $detail.foreground_class=[NimboImportQa.Native]::ClassName($foreground)
        $detail.foreground_title=[NimboImportQa.Native]::Title($foreground)
        $detail.foreground_is_settings=($foreground -eq $Window)
        $detail.foreground_owned_by_settings=([NimboImportQa.Native]::GetWindow($foreground,4) -eq $Window)
    }
    $result.checks.Add([pscustomobject]$detail)
    Save-QaPickerDiagnostic $Run $Window $Name
    throw 'No expected owned Win32 import dialog opened.'
}

function Wait-QaPickerClosed($Run, [IntPtr]$Window, [IntPtr]$Dialog, [string]$Title) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        if ([NimboQa.Native]::GetForegroundWindow() -eq $Window -and
            -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) {
            # Allow the native modal loop to unwind and UIA to refresh before
            # delivering another independent activation. Recheck ownership.
            Start-Sleep -Milliseconds 300
            Assert-QaAlive $Run
            if ([NimboQa.Native]::GetForegroundWindow() -eq $Window -and
                -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) { return }
        }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw 'The owned picker did not return to Configurações.'
}

function Select-QaFixture($Run, [IntPtr]$Window, [IntPtr]$Dialog, [string]$Title, [string]$Fixture) {
    # Only accept the exact synthetic fixture generated below, inside this
    # random scratch directory. Do not enumerate the dialog's file listings.
    $fixturePath = (Resolve-Path -LiteralPath $Fixture).Path
    $expectedParent = (Resolve-Path -LiteralPath $scratch).Path
    if ((Split-Path -Parent $fixturePath) -cne $expectedParent -or
        (Split-Path -Leaf $fixturePath) -cnotin @('synthetic-history.json','synthetic-bookmarks.html')) {
        throw 'Refusing to send a non-synthetic file to the import dialog.'
    }
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or
        -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) {
        throw 'The expected dialog lost focus; no fixture path was entered.'
    }
    $root = [Windows.Automation.AutomationElement]::FromHandle($Dialog)
    # Common Item Dialog's file-name control is ID 1148. On some Windows
    # versions this is the edit itself; on others it contains the edit.
    # ID 1 is the affirmative Open pushbutton. Never guess by screen position.
    $filenameId=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty,'1148')
    $editType=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Edit)
    $buttonId=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty,'1')
    $buttonType=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button)
    $confirmCondition=[Windows.Automation.AndCondition]::new($buttonId,$buttonType)
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $edit=$null
    $confirm=$null
    do {
        $edit=$null
        $fileControl=$root.FindFirst([Windows.Automation.TreeScope]::Descendants,$filenameId)
        if ($fileControl) {
            if ($fileControl.Current.ControlType -eq [Windows.Automation.ControlType]::Edit) { $edit=$fileControl }
            else { $edit=$fileControl.FindFirst([Windows.Automation.TreeScope]::Descendants,$editType) }
        }
        $confirm=$root.FindFirst([Windows.Automation.TreeScope]::Descendants,$confirmCondition)
        if ((-not $edit -or -not $confirm) -and
            [NimboQa.Native]::GetForegroundWindow() -eq $Dialog -and
            (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) {
            $native=Find-QaNativePickerControls $Dialog $Run.Root.Id 'Open'
            if ($native) { $edit=$native.edit; $confirm=$native.button }
        }
        if ($edit -and $confirm -and $edit.Current.ProcessId -eq $Run.Root.Id -and
            $confirm.Current.ProcessId -eq $Run.Root.Id -and $edit.Current.IsEnabled -and -not $confirm.Current.IsOffscreen) { break }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt [Math]::Min($TimeoutSeconds,5))
    if (-not $edit -or -not $confirm -or -not $edit.Current.IsEnabled -or $confirm.Current.IsOffscreen -or
        $edit.Current.IsOffscreen -or $edit.Current.ProcessId -ne $Run.Root.Id -or
        $confirm.Current.ProcessId -ne $Run.Root.Id) {
        if ([NimboPickerQa.Native]::OwnedDialog($Dialog,$Window,$Run.Root.Id,$Title)) {
            $raw=@([NimboPickerQa.Native]::Find($Dialog,$Run.Root.Id,'Open',''))
            $result.checks.Add([pscustomobject]@{name='native-picker-diagnostic';status='observed';raw_pair=($raw.Count -eq 2);controls=@([NimboPickerQa.Native]::Inventory($Dialog,$Run.Root.Id))})
            $allowed=@('', 'synthetic-history.json','synthetic-bookmarks.html',
                       (Join-Path $scratch 'synthetic-history.json'),(Join-Path $scratch 'synthetic-bookmarks.html'))
            if (Set-QaNativePickerFixture $Dialog $Window $Run.Root.Id $Title 'Open' $fixturePath '' $allowed) {
                Wait-QaPickerClosed $Run $Window $Dialog $Title
                return
            }
        }
        throw 'Cannot safely identify the native file-name edit and Open button.'
    }
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or
        -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) {
        throw 'The owned picker lost focus before entering the fixture.'
    }
    $value=[Windows.Automation.ValuePattern]$edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    if ($value.Current.IsReadOnly) { throw 'The native file-name edit is read-only.' }
    $value.SetValue($fixturePath)
    if ($value.Current.Value -cne $fixturePath -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or
        -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) {
        throw 'The native dialog did not retain the verified synthetic file path.'
    }
    # Open starts disabled on some native picker versions. Require it to
    # become enabled and remain in the expected process after exact readback.
    $clock.Restart()
    while (-not $confirm.Current.IsEnabled -and $clock.Elapsed.TotalSeconds -lt 3) {
        if ([NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or
            -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) { throw 'Picker changed before Open.' }
        Start-Sleep -Milliseconds 100
    }
    if (-not $confirm.Current.IsEnabled -or $confirm.Current.IsOffscreen -or
        $confirm.Current.ProcessId -ne $Run.Root.Id -or $value.Current.Value -cne $fixturePath -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Dialog -or -not (Is-OwnedDialog $Dialog $Window $Run.Root.Id $Title)) {
        throw 'The verified Open control or synthetic path changed before confirmation.'
    }
    $invoke=[Windows.Automation.InvokePattern]$confirm.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
    $invoke.Invoke()
    Wait-QaPickerClosed $Run $Window $Dialog $Title
}

try {
    $run = Start-QaBrowser @('--profile',$profile,'nimbo://settings') $profile
    $window = Wait-Settings $run
    $before = Get-HistoryFingerprint $profile
    $dialog = Open-QaPicker $run $window $buttonName $dialogTitle
    $result.checks.Add([pscustomobject]@{name='opened-native-import-dialog';status='pass';class='#32770';title=$dialogTitle})
    # Verify again immediately before sending Escape. Nothing is typed into a
    # file picker, no file path is read and no screenshot of file listings taken.
    if ([NimboQa.Native]::GetForegroundWindow() -ne $dialog -or -not (Is-OwnedDialog $dialog $window $run.Root.Id)) {
        throw 'The expected history import dialog lost focus; refusing to send Escape.'
    }
    [Windows.Forms.SendKeys]::SendWait('{ESC}')
    Wait-QaPickerClosed $run $window $dialog $dialogTitle
    if ((Get-HistoryFingerprint $profile) -ne $before) { throw 'History was changed despite cancellation.' }
    $result.checks.Add([pscustomobject]@{name='cancelled-with-no-history-write';status='pass'})

    # A real import through the normal Settings UI, not a CLI shortcut or a
    # mock profile method. Only synthetic URLs and file contents are provided.
    $historyFixture=Join-Path $scratch 'synthetic-history.json'
    @'
{"Browser History":[
{"url":"https://first.example/","title":"Primeiro","time_usec":1000000},
{"url":"https://second.example/","title":"Segundo","time_usec":2000000},
{"url":"https://FIRST.example/","title":"Duplicado","time_usec":1000100},
{"url":"javascript:alert(1)","title":"Ignorado","time_usec":3000000}]}
'@ | Set-Content -LiteralPath $historyFixture -Encoding utf8
    $historySourceHash=(Get-FileHash -LiteralPath $historyFixture -Algorithm SHA256).Hash
    $dialog=Open-QaPicker $run $window $buttonName $dialogTitle -AccessibilityInvoke
    $result.checks.Add([pscustomobject]@{name='reopened-native-history-picker-via-accessibility';status='pass'})
    Select-QaFixture $run $window $dialog $dialogTitle $historyFixture
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $historyPath=Join-Path $profile 'history.jsonl'
    do {
        Assert-QaAlive $run
        if ((Get-HistoryFingerprint $profile) -ne $before -and (Test-Path -LiteralPath $historyPath -PathType Leaf)) { break }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not (Test-Path -LiteralPath $historyPath -PathType Leaf)) { throw 'The selected history fixture was never persisted.' }
    $visits=@(Get-Content -LiteralPath $historyPath | ForEach-Object { ConvertFrom-Json -InputObject $_ })
    if ($visits.Count -ne 2 -or $visits[0].address -cne 'https://first.example/' -or
        $visits[0].title -cne 'Primeiro' -or $visits[0].at -ne 1 -or
        $visits[1].address -cne 'https://second.example/' -or $visits[1].at -ne 2 -or
        (Get-FileHash -LiteralPath $historyFixture -Algorithm SHA256).Hash -cne $historySourceHash) {
        throw 'History import did not persist the exact safe, deduplicated synthetic records.'
    }
    $result.checks.Add([pscustomobject]@{name='selected-history-fixture-persisted';status='pass';records=2;source_unchanged=$true})

    $bookmarksFixture=Join-Path $scratch 'synthetic-bookmarks.html'
    @'
<!DOCTYPE NETSCAPE-Bookmark-file-1>
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><A HREF="https://one.example/?a=1&b=2">Pão &amp; café</A>
    <DT><A HREF="https://ONE.example/?a=1&b=2">Duplicado</A>
    <DT><A HREF="https://two.example/" ADD_DATE="1">Segundo</A>
    <DT><A HREF="file:///C:/Synthetic/private.txt">Ignorado</A>
</DL><p>
'@ | Set-Content -LiteralPath $bookmarksFixture -Encoding utf8
    $bookmarksSourceHash=(Get-FileHash -LiteralPath $bookmarksFixture -Algorithm SHA256).Hash
    $bookmarkButton='Importar favoritos de um arquivo HTML'
    $bookmarkTitle='Importar favoritos de um arquivo HTML'
    $dialog=Open-QaPicker $run $window $bookmarkButton $bookmarkTitle -AccessibilityInvoke
    $result.checks.Add([pscustomobject]@{name='opened-native-bookmarks-picker-via-accessibility';status='pass'})
    Select-QaFixture $run $window $dialog $bookmarkTitle $bookmarksFixture
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $bookmarksPath=Join-Path $profile 'bookmarks.json'
    do {
        Assert-QaAlive $run
        if (Test-Path -LiteralPath $bookmarksPath -PathType Leaf) { break }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not (Test-Path -LiteralPath $bookmarksPath -PathType Leaf)) { throw 'The selected bookmarks fixture was never persisted.' }
    $bookmarks=@(ConvertFrom-Json -InputObject (Get-Content -LiteralPath $bookmarksPath -Raw))
    if ($bookmarks.Count -ne 2 -or $bookmarks[0].address -cne 'https://one.example/?a=1&b=2' -or
        $bookmarks[0].title -cne 'Pão & café' -or $bookmarks[1].address -cne 'https://two.example/' -or
        (Get-FileHash -LiteralPath $bookmarksFixture -Algorithm SHA256).Hash -cne $bookmarksSourceHash) {
        throw 'HTML import did not persist the exact safe, deduplicated synthetic bookmarks.'
    }
    $result.checks.Add([pscustomobject]@{name='selected-html-bookmarks-fixture-persisted';status='pass';records=2;source_unchanged=$true})
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }

    # A separate private profile must not offer an enabled history import.
    $run = Start-QaBrowser @('--profile',$private,'--private','nimbo://settings') $private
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
    foreach ($name in @($buttonName,'Importar favoritos do Chrome e do Edge','Importar favoritos de um arquivo HTML',
                        'Exportar favoritos (HTML)','Exportar histórico (JSON)')) {
        $button = Get-Importer $window $name
        if ($button -and $button.Current.IsEnabled) { throw 'Private window permits profile exchange.' }
    }
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
    if (Test-Path -LiteralPath $private) { throw 'Opening private settings created a persistent profile.' }
    $result.checks.Add([pscustomobject]@{name='private-import-unavailable';status='pass'})
    $result.status='pass'
    'ok: native picker cancellation and actual synthetic history/HTML imports; private profile exchange unavailable'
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
