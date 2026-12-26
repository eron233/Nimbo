#Requires -Version 7.0
# Real packaged browser, independent persistent profiles and a private window.
# All cookies, storage and page contents are synthetic, on one numeric loopback origin.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/profile-isolation",
    [ValidateRange(10,180)][int]$TimeoutSeconds = 45,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference='Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running; no QA input will be sent.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
if (-not ('NimboProfileQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Text;
using System.Runtime.InteropServices;
namespace NimboProfileQa {
    public static class Native {
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder text, int capacity);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int capacity);
        private delegate bool EnumWindowProc(IntPtr hwnd, IntPtr data);
        [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowProc callback, IntPtr data);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
        [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumWindowProc callback, IntPtr data);
        [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr child);
        [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageTimeoutW")]
        static extern IntPtr ReadText(IntPtr hwnd, uint msg, UIntPtr wp, StringBuilder buffer, uint flags, uint ms, out UIntPtr result);
        public static bool VisibleStaticContains(IntPtr dialog, uint pid, string expected) {
            if (Pid(dialog)!=pid || ClassName(dialog)!="#32770" || Title(dialog)!="Nimbo" || !IsWindowVisible(dialog)) return false;
            bool found=false;
            int inspected=0;
            EnumChildWindows(dialog,(child,data) => {
                if (Pid(child)!=pid || !IsChild(dialog,child) || !IsWindowVisible(child) || ClassName(child)!="Static") return true;
                if (++inspected>8) return false;
                var buffer=new StringBuilder(4096);
                UIntPtr count;
                if (ReadText(child,0x000D,(UIntPtr)buffer.Capacity,buffer,2,200,out count)!=IntPtr.Zero &&
                    count.ToUInt64()<(ulong)buffer.Capacity && buffer.ToString().Contains(expected,StringComparison.Ordinal))
                    found=true;
                return !found;
            },IntPtr.Zero);
            return found;
        }
        [DllImport("user32.dll", EntryPoint="PostMessageW", ExactSpelling=true, SetLastError=true)] static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);
        public static bool CloseVerifiedLeaseAlert(IntPtr dialog, uint pid) {
            // Close only the already verified error-only modal, never a
            // consent picker. No keyboard focus or process termination.
            return Pid(dialog)==pid && ClassName(dialog)=="#32770" && Title(dialog)=="Nimbo" &&
                VisibleStaticContains(dialog,pid,"Este perfil do Nimbo já está em uso") &&
                PostMessageW(dialog,0x0010,IntPtr.Zero,IntPtr.Zero);
        }
        // The exclusive Windows QA desktop permits a real click only on an
        // exposed point of a uniquely identified synthetic browser window.
        [StructLayout(LayoutKind.Sequential)] struct Point { public int X,Y; }
        [StructLayout(LayoutKind.Sequential)] struct Rect { public int L,T,R,B; }
        [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flags);
        [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
        [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect rect);
        [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
        [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
        [DllImport("user32.dll")] static extern void mouse_event(uint f,uint x,uint y,uint data,UIntPtr extra);
        public static bool BrowserOwned(IntPtr h,uint pid) {
            return h!=IntPtr.Zero && Pid(h)==pid && GetAncestor(h,2)==h &&
                ClassName(h)!="#32770" && IsWindowVisible(h) && IsWindowEnabled(h);
        }
        static bool HitBrowser(IntPtr h,uint pid,Point p) {
            var hit=WindowFromPoint(p);
            return hit!=IntPtr.Zero && Pid(hit)==pid && (hit==h || IsChild(h,hit));
        }
        public static bool ClickBrowser(IntPtr h,uint pid) {
            Rect rect;
            if (!BrowserOwned(h,pid) || !GetWindowRect(h,out rect) || rect.R<=rect.L || rect.B<=rect.T) return false;
            foreach (int x in new[]{25,50,75}) foreach (int y in new[]{35,55,75}) {
                var point=new Point {X=rect.L+(rect.R-rect.L)*x/100,Y=rect.T+(rect.B-rect.T)*y/100};
                if (!HitBrowser(h,pid,point)) continue;
                if (!SetCursorPos(point.X,point.Y) || !BrowserOwned(h,pid) || !HitBrowser(h,pid,point)) return false;
                mouse_event(2,0,0,0,UIntPtr.Zero);mouse_event(4,0,0,0,UIntPtr.Zero);
                return true;
            }
            return false;
        }
        public static uint Pid(IntPtr hwnd) { uint value; GetWindowThreadProcessId(hwnd,out value); return value; }
        public static IntPtr[] VisibleWindowsForPid(uint expectedPid) {
            var windows = new List<IntPtr>();
            // EnumWindows enumerates top-level HWNDs synchronously. Retain
            // only visible windows belonging to the single test process.
            EnumWindows((hwnd,data) => {
                if (Pid(hwnd) == expectedPid && IsWindowVisible(hwnd)) windows.Add(hwnd);
                return true;
            }, IntPtr.Zero);
            return windows.ToArray();
        }
        // Failure-only inventory: distinguish an invisible startup browser,
        // a native error alert and the absence of any owned desktop window.
        public static IntPtr[] OwnedWindowsForDiagnostic(uint expectedPid) {
            var windows = new List<IntPtr>();
            EnumWindows((hwnd,data) => {
                if (Pid(hwnd) == expectedPid) windows.Add(hwnd);
                return windows.Count < 32;
            }, IntPtr.Zero);
            return windows.ToArray();
        }
        public static bool Visible(IntPtr hwnd) { return IsWindowVisible(hwnd); }
        public static string StartupAlertText(IntPtr dialog, uint pid) {
            if (Pid(dialog)!=pid || ClassName(dialog)!="#32770" || Title(dialog)!="Nimbo" || !IsWindowVisible(dialog)) return "";
            string message="";
            int inspected=0;
            EnumChildWindows(dialog,(child,data) => {
                if (Pid(child)!=pid || !IsChild(dialog,child) || !IsWindowVisible(child) || ClassName(child)!="Static") return true;
                if (++inspected>8) return false;
                var buffer=new StringBuilder(4096);
                UIntPtr count;
                if (ReadText(child,0x000D,(UIntPtr)buffer.Capacity,buffer,2,200,out count)!=IntPtr.Zero &&
                    count.ToUInt64()<(ulong)buffer.Capacity &&
                    buffer.ToString().StartsWith("O Nimbo precisou fechar.",StringComparison.Ordinal))
                    message=buffer.ToString();
                return message.Length==0;
            },IntPtr.Zero);
            return message;
        }
        public static string ClassName(IntPtr hwnd) { var value=new StringBuilder(256); GetClassName(hwnd,value,value.Capacity); return value.ToString(); }
        public static string Title(IntPtr hwnd) { var value=new StringBuilder(256); GetWindowText(hwnd,value,value.Capacity); return value.ToString(); }
    }
}
'@
}
$exe=(Resolve-Path -LiteralPath (Join-Path $Package 'nimbo.exe')).Path
$Evidence=New-QaEvidence $Evidence
$scratch=New-QaScratch
$profileA=Join-Path $scratch 'profile-a'
$profileB=Join-Path $scratch 'profile-b'
$privateProfile=Join-Path $scratch 'private-unused'
$privateTemp=Join-Path $scratch 'private-engine-temp'
New-Item -ItemType Directory -Path $privateTemp | Out-Null
$fixture=$null
$runA=$null; $runB=$null; $duplicate=$null; $privateRun=$null
$key='nimbo_qa_'+[Guid]::NewGuid().ToString('N')
$result=[ordered]@{
    schema=1; status='running'; platform='Windows x64'; started_utc=[DateTime]::UtcNow.ToString('o')
    binary_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    checks=[Collections.Generic.List[object]]::new()
}

function Assert-PrivateDiskCacheAbsent([string]$Name) {
    # The root is freshly created for these two synthetic private launches.
    # Inspect only filenames under that root, never cache contents.
    $files=@(Get-ChildItem -LiteralPath $privateTemp -Recurse -File -Force -Filter 'cache.sqlite3*')
    if ($files.Count -ne 0) { throw 'The private engine created an HTTP disk cache in its synthetic temporary root.' }
    $result.checks.Add([pscustomobject]@{name=$Name;status='pass';disk_cache_files=0})
}

function New-IdentityPage([string]$Name, [string]$Expect, [string]$ExpectSession, [string]$WriteValue='') {
    # Values are fixed synthetic literals. No cookies or storage of actual sites are read.
    $before=if ($Expect) { "'$Expect'" } else { 'null' }
    $beforeSession=if ($ExpectSession) { "'$ExpectSession'" } else { 'null' }
    $write=if ($WriteValue) { "'$WriteValue'" } else { 'null' }
    $title="Nimbo-QA-Identity-$Name-$([Guid]::NewGuid().ToString('N').Substring(0,8))"
    $route="/identity-$Name-$([Guid]::NewGuid().ToString('N')).html"
    $html=@"
<!doctype html><meta charset="utf-8"><title>QA identidade carregando</title>
<style>html,body{margin:0;min-height:100%;background:#b91c1c;color:white;font:22px Arial}</style>
<h1 id="state">Teste de identidade sintética</h1>
<script>
const key='$key', expected=$before, expectedSession=$beforeSession, writeValue=$write;
function readCookie() {
    const entry=document.cookie.split(';').map(value=>value.trim()).find(value=>value.startsWith(key+'='));
    return entry===undefined?null:entry.slice(key.length+1);
}
try {
    if (readCookie()!==expected || localStorage.getItem(key)!==expected ||
        sessionStorage.getItem(key)!==expectedSession) throw Error('unexpected prior state');
    if (writeValue!==null) {
        document.cookie=key+'='+writeValue+'; Path=/; Max-Age=3600; SameSite=Lax';
        localStorage.setItem(key,writeValue);
        sessionStorage.setItem(key,writeValue);
        if (readCookie()!==writeValue || localStorage.getItem(key)!==writeValue ||
            sessionStorage.getItem(key)!==writeValue) throw Error('write not observed');
    }
    document.getElementById('state').textContent='Identidade sintética confirmada';
    document.documentElement.style.background='#169b59';document.body.style.background='#169b59';
    document.title='$title';
} catch (_) {
    document.title='Nimbo-QA-FALHA-identidade-$Name';
}
</script>
"@
    $bytes=[Text.UTF8Encoding]::new($false).GetBytes($html)
    $url=$fixture.Register($route,$bytes)
    return [pscustomobject]@{index=1; title=$title; rgb=@(22,155,89); route=$route; url=$url}
}

function Get-IdentityWindow($Run) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        $h=$Run.Root.MainWindowHandle
        # MainWindowHandle already identifies the process's main top-level
        # window. Extra helper windows or pre-render titles are not a new
        # prerequisite for acquiring focus. Wait-QaPage still verifies them
        # against the fresh expected document title plus actual pixels.
        if ($h -ne [IntPtr]::Zero -and $Run.Root.StartTime.ToUniversalTime().Ticks -eq $Run.RootStart -and
            [NimboProfileQa.Native]::BrowserOwned($h,$Run.Root.Id)) { return $h }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 5)
    $owned=($h -ne [IntPtr]::Zero -and [NimboProfileQa.Native]::Pid($h) -eq $Run.Root.Id)
    $matchesStart=($Run.Root.StartTime.ToUniversalTime().Ticks -eq $Run.RootStart)
    Write-Warning "Identity focus fallback: main_handle_present=$($h -ne [IntPtr]::Zero), pid_matches=$owned, start_matches=$matchesStart"
    if ($owned) { Write-Warning "Owned main window class=$([NimboProfileQa.Native]::ClassName($h)), browser_owned=$([NimboProfileQa.Native]::BrowserOwned($h,$Run.Root.Id))" }
    throw 'Exact owned synthetic identity browser window unavailable.'
}

function Confirm-IdentityWindow($Run,[IntPtr]$Handle) {
    Assert-QaAlive $Run
    if ($Run.Root.StartTime.ToUniversalTime().Ticks -ne $Run.RootStart -or
        $Run.Root.MainWindowHandle -ne $Handle -or
        -not [NimboProfileQa.Native]::BrowserOwned($Handle,$Run.Root.Id)) { throw 'Owned synthetic browser changed during focus recovery.' }
}

function Arrange-IdentityWindows($A,$B) {
    $ha=Get-IdentityWindow $A
    $hb=Get-IdentityWindow $B
    if ($ha -eq $hb -or $A.Root.Id -eq $B.Root.Id) { throw 'Expected distinct owned browser windows.' }
    $area=[Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $w=[int][Math]::Floor(($area.Width-24)/2);$height=$area.Height-16
    if ($w -lt 440 -or $height -lt 360) { throw 'Exclusive desktop too small for independent identity windows.' }
    foreach ($pair in @(@{run=$A;h=$ha;x=$area.Left+8},@{run=$B;h=$hb;x=$area.Left+16+$w})) {
        Confirm-IdentityWindow $pair.run $pair.h
        # The browser may launch maximized on this small CI display.
        # Restore just this verified process's top-level window first.
        $null=[NimboQa.Native]::ShowWindowAsync($pair.h,9)
        Start-Sleep -Milliseconds 200
        Confirm-IdentityWindow $pair.run $pair.h
        if (-not [NimboQa.Native]::MoveWindow($pair.h,$pair.x,$area.Top+8,$w,$height,$true)) { throw 'Cannot arrange owned synthetic browser.' }
    }
    Start-Sleep -Milliseconds 300
    Confirm-IdentityWindow $A $ha
    Confirm-IdentityWindow $B $hb
    $ra=Get-QaWindowRect $A;$rb=Get-QaWindowRect $B
    if (-not $ra -or -not $rb -or $ra.IntersectsWith($rb)) { throw 'Owned identity windows overlap; no input sent.' }
    'ok: two independent owned browser windows arranged without overlap'
}

function Recover-IdentityFocus($Run,$Peer=$null) {
    # Only used after the existing foreground acquisition reports its
    # specific focus failure. Never recover a failed page/title/paint check.
    $h=Get-IdentityWindow $Run
    if ([NimboQa.Native]::GetForegroundWindow() -eq $h) { return }
    if ($Peer) { Arrange-IdentityWindows $Peer $Run }
    Confirm-IdentityWindow $Run $h
    if ([NimboQa.Native]::GetForegroundWindow() -ne $h -and
        -not [NimboProfileQa.Native]::ClickBrowser($h,$Run.Root.Id)) { throw 'Owned synthetic browser has no verified exposed point.' }
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        Confirm-IdentityWindow $Run $h
        if ([NimboQa.Native]::GetForegroundWindow() -eq $h) { return }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 2)
    throw 'Verified synthetic browser click did not acquire foreground.'
}

function Ensure-IdentityFocus($Run,$Peer=$null) {
    try { $null=Focus-QaWindow $Run }
    catch {
        if ($_.Exception.Message -cne 'Cannot acquire the owned browser window; refusing to send keyboard input.') { throw }
        Recover-IdentityFocus $Run $Peer
    }
}

function Save-IdentityFailureDiagnostic($Run,$Page,[string]$Name) {
    # Only inspect the exact synthetic process before cleanup. No screenshot,
    # input, retry of a failed page, or reading another application's title.
    $Run.Root.Refresh()
    $alive=-not $Run.Root.HasExited
    $identity=$alive -and $Run.Root.StartTime.ToUniversalTime().Ticks -eq $Run.RootStart
    $record=[ordered]@{name="$Name-diagnostic";status='fail';fixture_requests=$fixture.Count($Page.route);
        alive=$alive;identity_matches=$identity;main_handle_present=$false;
        foreground_owned=$false;expected_title_seen=$false;owned_windows=@();process_count=$null}
    if ($identity) {
        $main=$Run.Root.MainWindowHandle
        $record.main_handle_present=($main -ne [IntPtr]::Zero)
        $foreground=[NimboQa.Native]::GetForegroundWindow()
        $record.foreground_owned=($foreground -ne [IntPtr]::Zero -and [NimboProfileQa.Native]::Pid($foreground) -eq $Run.Root.Id)
        $record.owned_windows=@(
            foreach ($hwnd in [NimboProfileQa.Native]::OwnedWindowsForDiagnostic($Run.Root.Id)) {
                if ([NimboProfileQa.Native]::Pid($hwnd) -ne $Run.Root.Id) { continue }
                $title=[NimboProfileQa.Native]::Title($hwnd)
                $expected=$title.StartsWith($Page.title,[StringComparison]::Ordinal)
                if ($expected) { $record.expected_title_seen=$true }
                # Title values are classified, not copied. Error text is read
                # only from the known Nimbo startup alert in this QA process.
                [pscustomobject]@{
                    class=[NimboProfileQa.Native]::ClassName($hwnd)
                    visible=[NimboProfileQa.Native]::Visible($hwnd)
                    is_main=($hwnd -eq $main)
                    is_expected_title=$expected
                    title_empty=([string]::IsNullOrEmpty($title))
                    startup_alert=[NimboProfileQa.Native]::StartupAlertText($hwnd,$Run.Root.Id)
                }
            }
        )
        $tree=Get-QaProcessTree $Run
        $record.process_count=$tree.processes.Count
    }
    $result.checks.Add([pscustomobject]$record)
}

function Check-Identity($Run, $Page, [string]$Name, $Peer=$null) {
    try {
        try { $ready=Wait-QaPage $Run @($Page) $TimeoutSeconds (Join-Path $Evidence "$Name.png") }
        catch {
            if ($_.Exception.Message -cne 'Cannot acquire the owned browser window; refusing to send keyboard input.') { throw }
            Recover-IdentityFocus $Run $Peer
            $ready=Wait-QaPage $Run @($Page) $TimeoutSeconds (Join-Path $Evidence "$Name.png")
        }
        if ($fixture.Count($Page.route) -lt 1) { throw "The real fixture was not requested: $Name" }
        $result.checks.Add([pscustomobject]@{name=$Name;status='pass';colour_share=$ready.colour_share;elapsed_ms=$ready.elapsed_ms;requests=$fixture.Count($Page.route)})
        "ok: $Name"
    } catch {
        try { Save-IdentityFailureDiagnostic $Run $Page $Name }
        catch { Write-Warning "Could not collect owned identity startup diagnostic: $($_.Exception.Message)" }
        throw
    }
}

function Navigate-Identity($Run,$Page,$Peer=$null) {
    # Reuse the real address bar in the already-owned tab. URL is exclusively
    # the fixture's generated ASCII numeric-loopback route, never user input.
    if ($Page.url -cnotmatch '^http://127\.0\.0\.1:[0-9]+/identity-[a-zA-Z0-9_-]+\.html$') {
        throw 'Refusing to type any URL except the generated loopback fixture.'
    }
    Ensure-IdentityFocus $Run $Peer
    Send-QaShortcut $Run '^l'
    Send-QaShortcut $Run ($Page.url+'{ENTER}')
}

function Test-OwnedLeaseAlert([IntPtr]$Handle,$Run) {
    return $Handle -ne [IntPtr]::Zero -and
        [NimboProfileQa.Native]::Pid($Handle) -eq $Run.Root.Id -and
        [NimboProfileQa.Native]::ClassName($Handle) -ceq '#32770' -and
        [NimboProfileQa.Native]::Title($Handle) -ceq 'Nimbo'
}

function Save-LeaseAlertDiagnostic($Run,[string]$BlockedRoute,[string]$Reason) {
    # Only metadata from the newly launched synthetic duplicate process.
    # No foreign window title/content or screenshot is read.
    $owned=@(
        foreach ($hwnd in [NimboProfileQa.Native]::VisibleWindowsForPid($Run.Root.Id)) {
            if ([NimboProfileQa.Native]::Pid($hwnd) -eq $Run.Root.Id) {
                [pscustomobject]@{class=[NimboProfileQa.Native]::ClassName($hwnd);title=[NimboProfileQa.Native]::Title($hwnd)}
            }
        }
    )
    $foreground=[NimboQa.Native]::GetForegroundWindow()
    $result.checks.Add([pscustomobject]@{
        name='duplicate-profile-alert-diagnostic';status='fail';reason=$Reason;owned_visible_windows=$owned
        foreground_owned=($foreground -ne [IntPtr]::Zero -and [NimboProfileQa.Native]::Pid($foreground) -eq $Run.Root.Id)
        blocked_fixture_requests=$fixture.Count($BlockedRoute)
    })
}

function Verify-DuplicateRefused($Run,$Owner,[string]$BlockedRoute,[string]$HistoryPath,[string]$HistoryHash) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $dialog=[IntPtr]::Zero
    do {
        Assert-QaAlive $Owner
        Assert-QaAlive $Run
        if ($fixture.Count($BlockedRoute) -ne 0) { throw 'A duplicate profile process loaded a page.' }
        # MB_SETFOREGROUND is a request, not a guarantee of foreground on
        # Windows. The previous run waited for a foreground-only alert while
        # the duplicate stayed alive and never loaded its fixture. Locate the
        # actual process-owned alert even when another window has focus.
        $matches=@(
            foreach ($hwnd in [NimboProfileQa.Native]::VisibleWindowsForPid($Run.Root.Id)) {
                if (Test-OwnedLeaseAlert $hwnd $Run) { $hwnd }
            }
        )
        if ($matches.Count -gt 1) {
            Save-LeaseAlertDiagnostic $Run $BlockedRoute 'ambiguous-owned-alerts'
            throw 'More than one exact duplicate-owned error dialog exists.'
        }
        if ($matches.Count -eq 1) { $dialog=$matches[0];break }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if ($dialog -eq [IntPtr]::Zero) {
        Save-LeaseAlertDiagnostic $Run $BlockedRoute 'no-owned-alert'
        throw 'The duplicate-profile refusal alert did not appear among the duplicate process windows.'
    }
    # Identify the actual lock violation, not any startup failure. Bounded
    # wait for the native alert's own accessibility text to become available.
    $kind=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Text)
    $matched=$false
    $clock.Restart()
    do {
        Assert-QaAlive $Run
        Assert-QaAlive $Owner
        if (-not (Test-OwnedLeaseAlert $dialog $Run)) { break }
        # The CI accessibility tree omitted the visible Win32 Static label
        # even though the exclusively owned modal was present. Read only
        # its bounded native label; retain the same exact message requirement.
        if ([NimboProfileQa.Native]::VisibleStaticContains($dialog,$Run.Root.Id,'Este perfil do Nimbo já está em uso')) {
            $matched=$true;break
        }
        try {
            $root=[Windows.Automation.AutomationElement]::FromHandle($dialog)
            $texts=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$kind)
            foreach ($entry in $texts) {
                if ($entry.Current.ProcessId -eq $Run.Root.Id -and $entry.Current.Name -and
                    $entry.Current.Name.Contains('Este perfil do Nimbo já está em uso',[StringComparison]::Ordinal)) {
                    $matched=$true;break
                }
            }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        if ($matched) { break }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt [Math]::Min($TimeoutSeconds,10))
    if (-not $matched) {
        Save-LeaseAlertDiagnostic $Run $BlockedRoute 'missing-exact-lock-message'
        throw 'The duplicate process did not display the exact profile lease refusal message.'
    }
    $result.checks.Add([pscustomobject]@{name='duplicate-exact-refusal-alert-observed';status='pass';initially_foreground=([NimboQa.Native]::GetForegroundWindow() -eq $dialog)})

    # The runner proved the exact refusal modal and its native label, but
    # Windows foreground activation was denied. A normal close of this
    # verified error-only modal is sufficient; never send global input.
    Assert-QaAlive $Run
    if (-not (Test-OwnedLeaseAlert $dialog $Run) -or
        -not [NimboProfileQa.Native]::CloseVerifiedLeaseAlert($dialog,$Run.Root.Id)) {
        Save-LeaseAlertDiagnostic $Run $BlockedRoute 'verified-error-dialog-close-failed'
        throw 'Cannot close the exact duplicate-owned refusal alert.'
    }
    if (-not $Run.Root.WaitForExit(15000) -or $Run.Root.ExitCode -eq 0) {
        throw 'The duplicate-profile process did not exit with a nonzero status.'
    }
    Assert-QaAlive $Owner
    if ($fixture.Count($BlockedRoute) -ne 0 -or
        (Get-FileHash -LiteralPath $HistoryPath -Algorithm SHA256).Hash -cne $HistoryHash) {
        throw 'The refused duplicate accessed a page or modified the existing profile history.'
    }
    $result.checks.Add([pscustomobject]@{name='duplicate-profile-refused-before-open';status='pass';exit_code=$Run.Root.ExitCode;fixture_requests=0;history_unchanged=$true})
    'ok: second process for the same profile refused without side effects'
}

try {
    $fixture=New-QaHttpFixture
    # No restored pages can overwrite the intentionally different state-check
    # pages. These are freshly created synthetic profile settings, not user data.
    foreach ($profile in @($profileA,$profileB)) {
        New-Item -ItemType Directory -Path $profile | Out-Null
        '{"restore_session":false}' | Set-Content -LiteralPath (Join-Path $profile 'settings.json') -Encoding utf8
    }
    $setA=New-IdentityPage 'set-a' '' '' 'qa-a'
    $setB=New-IdentityPage 'set-b' '' '' 'qa-b'
    $readA=New-IdentityPage 'read-a' 'qa-a' 'qa-a'
    $readB=New-IdentityPage 'read-b' 'qa-b' 'qa-b'
    $restartA=New-IdentityPage 'restart-a' 'qa-a' ''
    $restartB=New-IdentityPage 'restart-b' 'qa-b' ''
    $blocked=New-IdentityPage 'blocked-duplicate' '' ''
    $privateSet=New-IdentityPage 'private-set' '' '' 'qa-private'
    $privateFresh=New-IdentityPage 'private-fresh' '' ''
    $runA=Start-QaProcess $exe @('--profile',$profileA,$setA.url) $profileA
    Check-Identity $runA $setA 'profile-a-positive-state'

    # A second executable uses exactly the same root. Supply an explicit
    # synthetic history import to prove Profile::open/import were not reached.
    $import=Join-Path $scratch 'duplicate-history.json'
    '{"Browser History":[{"url":"https://never-imported.example/","title":"fixture","time_usec":1000000}]}' |
        Set-Content -LiteralPath $import -Encoding utf8
    $history=Join-Path $profileA 'history.jsonl'
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        if (Test-Path -LiteralPath $history -PathType Leaf) { break }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not (Test-Path -LiteralPath $history -PathType Leaf)) { throw 'Profile A did not record its synthetic visit.' }
    $historyHash=(Get-FileHash -LiteralPath $history -Algorithm SHA256).Hash
    $duplicate=Start-QaProcess $exe @('--profile',$profileA,'--import-history',$import,$blocked.url) $profileA
    Verify-DuplicateRefused $duplicate $runA $blocked.route $history $historyHash
    try { Close-QaProcess $duplicate } finally { $duplicate=$null }

    # B is a genuine second host process, on the SAME origin as A.
    $runB=Start-QaProcess $exe @('--profile',$profileB,$setB.url) $profileB
    Check-Identity $runB $setB 'profile-b-independent-positive-state' $runA
    Assert-QaAlive $runA
    Navigate-Identity $runA $readA $runB
    Check-Identity $runA $readA 'profile-a-state-intact-while-b-running' $runB
    Assert-QaAlive $runB
    Navigate-Identity $runB $readB $runA
    Check-Identity $runB $readB 'profile-b-state-intact-while-a-running' $runA
    try { Close-QaProcess $runB -RequireCleanExit } finally { $runB=$null }
    try { Close-QaProcess $runA -RequireCleanExit } finally { $runA=$null }

    # Same live fixture, same origin and original roots; new host processes.
    $runA=Start-QaProcess $exe @('--profile',$profileA,$restartA.url) $profileA
    Check-Identity $runA $restartA 'profile-a-cookie-and-local-storage-persist'
    try { Close-QaProcess $runA -RequireCleanExit } finally { $runA=$null }
    $runB=Start-QaProcess $exe @('--profile',$profileB,$restartB.url) $profileB
    Check-Identity $runB $restartB 'profile-b-cookie-and-local-storage-persist'
    try { Close-QaProcess $runB -RequireCleanExit } finally { $runB=$null }

    # Private receives neither persistent identity and does not reuse its own
    # state on another private launch. Do not inspect temporary engine files.
    $privateRun=Start-QaProcess $exe @('--profile',$privateProfile,'--private',$privateSet.url) $privateProfile -TempDirectory $privateTemp
    Check-Identity $privateRun $privateSet 'private-independent-positive-state'
    Assert-PrivateDiskCacheAbsent 'private-first-live-has-no-disk-cache'
    try { Close-QaProcess $privateRun -RequireCleanExit } finally { $privateRun=$null }
    $privateRun=Start-QaProcess $exe @('--profile',$privateProfile,'--private',$privateFresh.url) $privateProfile -TempDirectory $privateTemp
    Check-Identity $privateRun $privateFresh 'new-private-session-starts-empty'
    Assert-PrivateDiskCacheAbsent 'private-second-live-has-no-disk-cache'
    try { Close-QaProcess $privateRun -RequireCleanExit } finally { $privateRun=$null }
    Assert-PrivateDiskCacheAbsent 'private-closed-has-no-disk-cache'
    if (Test-Path -LiteralPath $privateProfile) { throw 'Private mode materialized the declared profile.' }
    $result.checks.Add([pscustomobject]@{name='private-profile-not-written';status='pass'})
    $result.status='pass'
} catch {
    $result.status='fail'
    $result.error=$_.Exception.Message
    throw
} finally {
    try {
        foreach ($run in @($duplicate,$privateRun,$runB,$runA)) {
            if ($run) { try { Close-QaProcess $run } catch { Write-Warning $_.Exception.Message } }
        }
    } finally {
        try { if ($fixture) { $fixture.Dispose() } }
        catch { $result.status='fail';$result.error=$_.Exception.Message;throw }
        finally {
            $result.finished_utc=[DateTime]::UtcNow.ToString('o')
            $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Evidence 'profile-isolation-results.json') -Encoding utf8
            Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
