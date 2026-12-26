#Requires -Version 7.0
# Practical manual tab suspension: real browser, exact AccessKit controls,
# literal-loopback HTML, observed reloads and preservation of protected tabs.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/suspension",
    [ValidateRange(15,90)][int]$TimeoutSeconds = 45,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference='Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive Windows test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) {
    throw 'An existing Nimbo process is running; no QA input will be sent.'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase

if (-not ('NimboSuspensionQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace NimboSuspensionQa {
    public static class Native {
        [StructLayout(LayoutKind.Sequential)] public struct Point { public int X,Y; }
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
        [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
        [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd,uint flags);
        [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
        [DllImport("user32.dll")] public static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
        public static uint OwnerPid(IntPtr hwnd) {
            uint pid; GetWindowThreadProcessId(hwnd,out pid); return pid;
        }
        public static IntPtr WindowAt(int x,int y) {
            return GetAncestor(WindowFromPoint(new Point { X=x,Y=y }),2);
        }
    }
}
'@
}

# All documents are registered in-memory with the same HTTP no-store fixture.
# The edit case's title changes only after real user-style input reaches its
# DOM form; simply setting browser state or writing a profile cannot fake it.
function New-QaSuspensionPages($Fixture) {
    $ids=@('pinned','edited','eligible','active')
    $colors=@('169b59','2358ab','b46718','8b359b')
    $nonce=[Guid]::NewGuid().ToString('N').Substring(0,8)
    for ($i=0;$i -lt $ids.Count;$i++) {
        $id=$ids[$i]; $hex=$colors[$i]
        $title="Nimbo-Suspend-$nonce-$id-clean"
        $editedTitle="Nimbo-Suspend-$nonce-$id-edited"
        $extra = if ($id -eq 'edited') {
            '<label for="qa-edit">Synthetic input</label><input id="qa-edit" type="text" autocomplete="off" autofocus>'
        } else { '' }
        $script = if ($id -eq 'edited') {
            "const field=document.getElementById('qa-edit');field.focus();field.addEventListener('input',()=>{if(field.value==='x'){history.pushState({draft:true},'',location.pathname+'#draft');document.title='$editedTitle';}else{document.title='$title';}});"
        } else { '' }
        $html=@"
<!doctype html><html><head><meta charset="utf-8"><title>Nimbo QA carregando</title>
<style>html,body{margin:0;min-height:100%;background:#d01010}body{font:20px sans-serif;color:white}main{padding:16px;width:45%;box-sizing:border-box}input{display:block;margin-top:10px;width:200px}#zoom-ruler{position:fixed;right:24px;top:80px;width:140px;height:90px;background:#d335cd}</style>
</head><body><main><h1>QA $id</h1>$extra</main><div id="zoom-ruler" aria-hidden="true"></div><script>
document.documentElement.style.background='#$hex';document.body.style.background='#$hex';
document.title='$title';$script
</script></body></html>
"@
        $bytes=[Text.UTF8Encoding]::new($false).GetBytes($html)
        $route="/suspend-$nonce-$id.html"
        $url=$Fixture.Register($route,$bytes)
        [pscustomobject]@{
            index=$i+1; id=$id; title=$title; edited_title=$editedTitle
            rgb=@(0,2,4 | ForEach-Object { [Convert]::ToInt32($hex.Substring($_,2),16) })
            route=$route; url=$url; sha256=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
            pinned=($id -eq 'pinned')
        }
    }
}

function Write-QaSuspensionProfile([string]$Profile,[object[]]$Pages) {
    if (Test-Path -LiteralPath $Profile) { throw 'Refusing to modify an existing profile.' }
    New-Item -ItemType Directory -Path $Profile | Out-Null
    # Disable automatic timed suspension only in this new synthetic profile,
    # so the one observed reload is attributable to the actual manual action.
    [IO.File]::WriteAllText((Join-Path $Profile 'settings.json'),
        ('{"suspend_after_minutes":0,"restore_session":true}'),[Text.UTF8Encoding]::new($false))
    $session = @{
        active=3
        tabs=@($Pages | ForEach-Object { @{address=$_.url; title=''; pinned=$_.pinned} })
    }
    [IO.File]::WriteAllText((Join-Path $Profile 'session.json'),
        ($session | ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
}

function Get-QaNamedControl([IntPtr]$Browser,[string]$Name,[int]$OwnerPid,[switch]$Clickable) {
    if ([NimboSuspensionQa.Native]::OwnerPid($Browser) -ne $OwnerPid) { return $null }
    $root=[Windows.Automation.AutomationElement]::FromHandle($Browser)
    $condition=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$Name)
    $matches=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
    $eligible=@(
        for ($i=0;$i -lt $matches.Count;$i++) {
            $element=$matches[$i]; $current=$element.Current
            if ($current.ProcessId -ne $OwnerPid -or $current.IsOffscreen) { continue }
            if ($Clickable -and (-not $current.IsEnabled -or $current.ControlType -notin @(
                [Windows.Automation.ControlType]::Button,
                [Windows.Automation.ControlType]::MenuItem))) { continue }
            $element
        }
    )
    if ($eligible.Count -eq 1) { return $eligible[0] }
    return $null
}

function Wait-QaNamedControl($Run,[IntPtr]$Browser,[string]$Name,[switch]$Clickable) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        Assert-QaAlive $Run
        try {
            $element=Get-QaNamedControl $Browser $Name $Run.Root.Id -Clickable:$Clickable
            if ($element) { return $element }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt [Math]::Min($TimeoutSeconds,20))
    throw "Required exact AccessKit control missing, ambiguous, disabled or offscreen: $Name"
}

function Save-QaSuspensionNoticeEvidence($Run,[IntPtr]$Browser,[string]$EvidenceDirectory) {
    # Capture only the owned foreground fixture browser, never the desktop.
    Assert-QaAlive $Run
    if ([NimboSuspensionQa.Native]::OwnerPid($Browser) -ne $Run.Root.Id -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) { return }
    $rect=Get-QaWindowRect $Run
    if ($rect) {
        $image=[Drawing.Bitmap]::new($rect.Width,$rect.Height)
        $graphics=[Drawing.Graphics]::FromImage($image)
        try {
            $graphics.CopyFromScreen($rect.Location,[Drawing.Point]::Empty,$rect.Size)
            if ([NimboQa.Native]::GetForegroundWindow() -eq $Browser -and
                [NimboSuspensionQa.Native]::OwnerPid($Browser) -eq $Run.Root.Id) {
                $image.Save((Join-Path $EvidenceDirectory 'manual-action-notice.png'),[Drawing.Imaging.ImageFormat]::Png)
            }
        } finally { $graphics.Dispose(); $image.Dispose() }
    }
    $root=[Windows.Automation.AutomationElement]::FromHandle($Browser)
    $all=$root.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
    $observed=@(
        for ($i=0; $i -lt [Math]::Min($all.Count,256); $i++) {
            try {
                $current=$all[$i].Current
                if ($current.ProcessId -ne $Run.Root.Id) { continue }
                [pscustomobject]@{name=$current.Name; type=$current.ControlType.ProgrammaticName;
                    enabled=$current.IsEnabled; offscreen=$current.IsOffscreen}
            } catch [Windows.Automation.ElementNotAvailableException] { }
        }
    )
    $observed | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'manual-action-controls.json') -Encoding utf8
}

function Click-QaOwnedControl($Run,[IntPtr]$Browser,$Element) {
    # UIA identifies the exact named button. Its own clickable point must be
    # within the expected foreground browser HWND; never guess coordinates.
    if (-not $Element -or -not $Element.Current.IsEnabled -or $Element.Current.IsOffscreen -or
        $Element.Current.ProcessId -ne $Run.Root.Id -or
        [NimboSuspensionQa.Native]::OwnerPid($Browser) -ne $Run.Root.Id -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
        throw 'The owned AccessKit control is not safely reachable; no click sent.'
    }
    $point=$Element.GetClickablePoint()
    $x=[int][Math]::Round($point.X);$y=[int][Math]::Round($point.Y)
    if ([NimboSuspensionQa.Native]::WindowAt($x,$y) -ne $Browser -or
        -not [NimboSuspensionQa.Native]::SetCursorPos($x,$y)) {
        throw 'The UIA clickable point is outside the expected browser.'
    }
    if ([NimboQa.Native]::GetForegroundWindow() -ne $Browser -or
        [NimboSuspensionQa.Native]::WindowAt($x,$y) -ne $Browser) {
        throw 'Foreground changed before click; no click sent.'
    }
    [NimboSuspensionQa.Native]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [NimboSuspensionQa.Native]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}

# Keep the physical menu opening, but use the real accessibility action for
# the unique menu item. AccessKit sends it through Nimbo's event loop.
function Invoke-QaSuspensionAction($Run,[IntPtr]$Browser,[string]$Name) {
    Assert-QaAlive $Run
    $element=Get-QaNamedControl $Browser $Name $Run.Root.Id -Clickable
    if (-not $element -or $element.Current.Name -cne $Name -or
        $element.Current.ProcessId -ne $Run.Root.Id -or $element.Current.IsOffscreen -or
        -not $element.Current.IsEnabled -or
        $Run.Root.StartTime.ToUniversalTime().Ticks -ne $Run.RootStart -or
        $Run.Root.MainWindowHandle -ne $Browser -or
        [NimboSuspensionQa.Native]::OwnerPid($Browser) -ne $Run.Root.Id -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
        throw 'The exact suspension menu item changed before activation; no action sent.'
    }
    $pattern=$null
    if (-not $element.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)) {
        throw 'The exact suspension menu item has no accessibility Invoke pattern.'
    }
    if ($element.Current.Name -cne $Name -or -not $element.Current.IsEnabled -or
        [NimboQa.Native]::GetForegroundWindow() -ne $Browser) {
        throw 'The suspension menu item changed before Invoke; no action sent.'
    }
    ([Windows.Automation.InvokePattern]$pattern).Invoke()
}

function Get-QaSuspensionCounts($Fixture,[object[]]$Pages) {
    $counts=[ordered]@{}
    foreach ($page in $Pages) { $counts[$page.id]=$Fixture.Count($page.route) }
    $counts
}

function Assert-QaSuspensionCounts($Actual,$Expected,[string]$Phase) {
    foreach ($key in $Expected.Keys) {
        if ($Actual[$key] -ne $Expected[$key]) {
            throw "Unexpected GET count for $key during ${Phase}: expected $($Expected[$key]), observed $($Actual[$key])."
        }
    }
}

$exe=(Resolve-Path -LiteralPath (Join-Path $Package 'nimbo.exe')).Path
$Evidence=New-QaEvidence $Evidence
$scratch=New-QaScratch
$profile=Join-Path $scratch 'profile'
$fixture=$null
$run=$null
$pages=$null
$result=[ordered]@{
    schema=1;platform='Windows x64';status='running';stage='prepare'
    started_utc=[DateTime]::UtcNow.ToString('o')
    binary_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    checks=[Collections.Generic.List[object]]::new()
}

function Check-QaVisible($Page,[string]$Name) {
    $ready=Wait-QaPage $run @($Page) $TimeoutSeconds (Join-Path $Evidence "$Name.png")
    $result.checks.Add([pscustomobject]@{name=$Name;status='pass';tab=$Page.id;
        visible_title=$Page.title;colour_share=$ready.colour_share;requests=$fixture.Count($Page.route)})
}

function Measure-SuspendZoomRuler($Page, [string]$SavePath="",[double]$Baseline=0,[double]$Min=0,[double]$Max=0) {
    Assert-QaAlive $run
    $window=$run.Root.MainWindowHandle
    if ($window -eq [IntPtr]::Zero -or [NimboSuspensionQa.Native]::OwnerPid($window) -ne $run.Root.Id -or
        $run.Root.StartTime.ToUniversalTime().Ticks -ne $run.RootStart -or
        -not $run.Root.MainWindowTitle.StartsWith($Page.title,[StringComparison]::Ordinal)) {
        throw 'Wrong owned fixture before ruler capture.'
    }
    if ([NimboQa.Native]::GetForegroundWindow() -ne $window) { throw 'Zoom measurement lost the owned foreground window.' }
    $rect=Get-QaWindowRect $run
    if (-not $rect) { throw 'Cannot capture the synthetic browser window.' }
    $image=[Drawing.Bitmap]::new($rect.Width,$rect.Height)
    $graphics=[Drawing.Graphics]::FromImage($image)
    try {
        $graphics.CopyFromScreen($rect.Location,[Drawing.Point]::Empty,$rect.Size)
        if ([NimboQa.Native]::GetForegroundWindow() -ne $window) { throw 'Foreground changed during optical zoom measurement.' }
        $max=0;$rows=0
        # The CSS ruler is a unique solid magenta. Sample every second
        # horizontal pixel and fourth row; require multiple contiguous rows.
        for ($y=0;$y -lt $image.Height;$y+=4) {
            $current=0;$rowMax=0
            for ($x=0;$x -lt $image.Width;$x+=2) {
                $p=$image.GetPixel($x,$y)
                if ([Math]::Abs([int]$p.R-211) -le 8 -and [Math]::Abs([int]$p.G-53) -le 8 -and [Math]::Abs([int]$p.B-205) -le 8) {
                    $current+=2
                    if ($current -gt $rowMax) { $rowMax=$current }
                } else { $current=0 }
            }
            if ($rowMax -ge 40) { $rows++ }
            if ($rowMax -gt $max) { $max=$rowMax }
        }
        if ($max -lt 40 -or $rows -lt 8) { return 0 }
        if ($SavePath -and (($Baseline -eq 0 -and $max -ge 60) -or
            ($Baseline -gt 0 -and $max/$Baseline -ge $Min -and $max/$Baseline -le $Max))) {
            if ([NimboQa.Native]::GetForegroundWindow() -ne $window) { throw 'Foreground changed before saving zoom evidence.' }
            $image.Save($SavePath,[Drawing.Imaging.ImageFormat]::Png)
        }
        return $max
    } finally { $graphics.Dispose();$image.Dispose() }
}

function Wait-SuspendZoomRatio($Page, [string]$Name,[double]$Baseline,[double]$Min,[double]$Max) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $width=0
    do {
        $width=Measure-SuspendZoomRuler $Page (Join-Path $Evidence "$Name.png") $Baseline $Min $Max
        if ($width -gt 0) {
            $ratio=$width/$Baseline
            if ($ratio -ge $Min -and $ratio -le $Max) {
                $result.checks.Add([pscustomobject]@{name=$Name;status='pass';baseline_px=$Baseline;width_px=$width;ratio=$ratio})
                "ok: $Name ($width px, ratio $([Math]::Round($ratio,3)))" | Write-Host
                return $width
            }
        }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw "$Name did not change the real rendered ruler into the expected range; baseline=$Baseline px, last=$width px"
}

try {
    $fixture=New-QaHttpFixture
    $pages=@(New-QaSuspensionPages $fixture)
    Write-QaSuspensionProfile $profile $pages
    $result.pages=@($pages | Select-Object id,index,pinned,sha256)
    $run=Start-QaProcess $exe @('--profile',$profile) $profile

    $result.stage='visit-initial-active'
    Check-QaVisible $pages[3] 'initial-active'
    $result.stage='visit-pinned'
    Send-QaShortcut $run '^1'
    Check-QaVisible $pages[0] 'initial-pinned'
    $result.stage='edit-background-form'
    Send-QaShortcut $run '^2'
    Check-QaVisible $pages[1] 'initial-edit-clean'
    Start-Sleep -Milliseconds 400
    # Active WebView is focused by normal Browse/Activate behavior. Send a
    # real character, not JS injection or a synthetic modification of flags.
    Send-QaShortcut $run 'x'
    $edited=[pscustomobject]@{
        id=$pages[1].id;index=$pages[1].index;title=$pages[1].edited_title
        rgb=$pages[1].rgb;route=$pages[1].route
    }
    Check-QaVisible $edited 'edit-input-observed'
    # Prove that the real engine's same-document URL event was applied by
    # the browser before suspension. A title change alone would not prove
    # that the renderer's history notification reached tab state.
    $draftAddress=$pages[1].url+'#draft'
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $draftObserved=$false
    do {
        Assert-QaAlive $run
        try {
            $draft=Get-Content -LiteralPath (Join-Path $profile 'session.json') -Raw | ConvertFrom-Json
            if (@($draft.tabs).Count -eq 4 -and $draft.active -eq 1 -and
                $draft.tabs[1].address -ceq $draftAddress -and $draft.tabs[1].title -ceq $edited.title) {
                $draftObserved=$true; break
            }
        } catch [System.Management.Automation.RuntimeException] { }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if (-not $draftObserved) { throw 'The same-document draft URL and title never reached the real saved browser session.' }
    $result.checks.Add([pscustomobject]@{name='same-document-draft-url-observed';status='pass';requests=$fixture.Count($pages[1].route)})
    $result.stage='visit-eligible'
    Send-QaShortcut $run '^3'
    Check-QaVisible $pages[2] 'initial-eligible'
    $zoomClock=[Diagnostics.Stopwatch]::StartNew()
    $eligibleBaseline=0
    do {
        $eligibleBaseline=Measure-SuspendZoomRuler $pages[2] (Join-Path $Evidence 'eligible-zoom-baseline.png')
        if ($eligibleBaseline -ge 60) { break }
        Start-Sleep -Milliseconds 200
    } while ($zoomClock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if ($eligibleBaseline -lt 60) { throw 'Cannot establish an optical zoom baseline for suspension.' }
    foreach ($i in 1..3) { Send-QaShortcut $run '^=';Start-Sleep -Milliseconds 150 }
    $eligibleZoom=Wait-SuspendZoomRatio $pages[2] 'eligible-zoom-before-suspend' $eligibleBaseline 1.25 1.43
    Send-QaShortcut $run '^4'
    Check-QaVisible $pages[3] 'active-before-action'
    $null=Wait-SuspendZoomRatio $pages[3] 'active-tab-default-zoom' $eligibleBaseline 0.94 1.06
    # Give final load-complete events time to arrive, so the one chosen
    # eligible background view is not still protected by loading/navigating.
    Start-Sleep -Milliseconds 1000
    $baseline=Get-QaSuspensionCounts $fixture $pages
    if (@($baseline.Values | Where-Object { $_ -lt 1 }).Count -ne 0) {
        throw 'Every tab must be visibly loaded from the HTTP fixture before suspension.'
    }
    $result.before=$baseline

    $result.stage='manual-action'
    $browser=Focus-QaWindow $run
    $menu=Wait-QaNamedControl $run $browser '☰' -Clickable
    Click-QaOwnedControl $run $browser $menu
    $null=Wait-QaNamedControl $run $browser 'Suspender abas em segundo plano' -Clickable
    Invoke-QaSuspensionAction $run $browser 'Suspender abas em segundo plano'
    $result.manual_activation='accessibility-invoke'
    $notice='1 aba(s) em segundo plano suspensa(s). Reabrem ao selecionar; não há garantia de preservar o estado da página.'
    $noticeFailure=$null
    try {
        $null=Wait-QaNamedControl $run $browser $notice
        $result.checks.Add([pscustomobject]@{name='manual-exact-action';status='pass';suspended_count=1})
    } catch {
        $noticeFailure=$_.Exception.Message
        $result.notice_error=$noticeFailure
        $result.checks.Add([pscustomobject]@{name='manual-exact-action';status='fail';error=$noticeFailure})
    } finally {
        try { Save-QaSuspensionNoticeEvidence $run $browser $Evidence }
        catch { $result.notice_evidence_error=$_.Exception.Message }
    }
    # Continue independently with the actual reload/form/pin checks even
    # when the status is absent. Missing exact status still fails this run.
    # Escape merely dismisses a still-open menu, if any. It is not a text edit
    # and no keyboard input is delivered to a window outside this test.
    Send-QaShortcut $run '{ESC}'
    Check-QaVisible $pages[3] 'active-after-action'
    Start-Sleep -Milliseconds 500
    $result.after_action=Get-QaSuspensionCounts $fixture $pages
    Assert-QaSuspensionCounts $result.after_action $baseline 'action / still-active tab'

    $result.stage='verify-protected-pinned'
    Send-QaShortcut $run '^1'
    Check-QaVisible $pages[0] 'pinned-retained'
    Start-Sleep -Milliseconds 500
    Assert-QaSuspensionCounts (Get-QaSuspensionCounts $fixture $pages) $baseline 'pinned tab reselect'
    $result.stage='verify-protected-edited'
    Send-QaShortcut $run '^2'
    Check-QaVisible $edited 'edited-form-retained'
    Start-Sleep -Milliseconds 500
    $null=Wait-QaPage $run @($edited) $TimeoutSeconds $null
    Assert-QaSuspensionCounts (Get-QaSuspensionCounts $fixture $pages) $baseline 'edited tab reselect'

    $result.stage='verify-eligible-reload'
    Send-QaShortcut $run '^3'
    Check-QaVisible $pages[2] 'eligible-reloaded'
    $expected=[ordered]@{}
    foreach ($key in $baseline.Keys) { $expected[$key]=$baseline[$key] }
    $expected.eligible=$baseline.eligible+1
    $clock=[Diagnostics.Stopwatch]::StartNew()
    while ($fixture.Count($pages[2].route) -lt $expected.eligible -and $clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        Assert-QaAlive $run
        Start-Sleep -Milliseconds 120
    }
    $null=Wait-QaPage $run @($pages[2]) $TimeoutSeconds $null
    Assert-QaSuspensionCounts (Get-QaSuspensionCounts $fixture $pages) $expected 'eligible tab reselect'
    $null=Wait-SuspendZoomRatio $pages[2] 'eligible-zoom-retained-after-real-reload' $eligibleZoom 0.94 1.06
    $result.stage='verify-original-active'
    Send-QaShortcut $run '^4'
    Check-QaVisible $pages[3] 'original-active-retained'
    Start-Sleep -Milliseconds 500
    $result.final=Get-QaSuspensionCounts $fixture $pages
    Assert-QaSuspensionCounts $result.final $expected 'original active tab reselect'

    $result.stage='close-and-check-session'
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
    $saved=Get-Content -LiteralPath (Join-Path $profile 'session.json') -Raw | ConvertFrom-Json
    if (@($saved.tabs).Count -ne 4 -or $saved.active -ne 3 -or -not $saved.tabs[0].pinned) {
        throw 'Manual suspension changed the persisted tab order, active selection or pinned state.'
    }
    for ($i=0;$i -lt 4;$i++) {
        $expectedAddress=if ($i -eq 1) { $draftAddress } else { $pages[$i].url }
        if ($saved.tabs[$i].address -cne $expectedAddress -or $saved.tabs[$i].pinned -ne $pages[$i].pinned) {
            throw 'Manual suspension changed a tab address (including the draft hash) or pin status.'
        }
    }
    $result.checks.Add([pscustomobject]@{name='session-order-and-pins-retained';status='pass'})
    if ($noticeFailure) {
        $result.stage='manual-action-notice'
        throw "Behavior checks completed, but required exact suspension status failed: $noticeFailure"
    }
    $result.status='pass';$result.stage='complete'
    'ok: manual background suspension reloads exactly one eligible tab; pinned, edited (including same-document draft URL) and active views remain live'
} catch {
    $result.status='fail';$result.error=$_.Exception.Message
    throw
} finally {
    try {
        if ($run) { Close-QaProcess $run }
    } finally {
        try {
            if ($fixture -and $pages) { $result.observed=Get-QaSuspensionCounts $fixture $pages }
        } finally {
            try {
                if ($fixture) { $fixture.Dispose() }
            } catch { $result.status='fail';$result.cleanup_error=$_.Exception.Message;throw }
            finally {
                try {
                    $result.finished_utc=[DateTime]::UtcNow.ToString('o')
                    $result | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Evidence 'suspension-results.json') -Encoding utf8
                } finally { Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue }
            }
        }
    }
}
