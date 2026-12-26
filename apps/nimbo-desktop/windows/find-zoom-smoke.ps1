#Requires -Version 7.0
# Real browser chrome shortcuts, DOM selection/scroll and rendered page zoom.
# All content is synthetic, served by a numeric loopback fixture on an exclusive desktop.
param(
    [string]$Package="$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence="$PSScriptRoot/../target/smoke/find-zoom",
    [ValidateRange(15,90)][int]$TimeoutSeconds=45,
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference='Stop'
if (-not $ExclusiveDesktop) { throw 'Run only on an exclusive Windows test desktop; pass -ExclusiveDesktop.' }
. "$PSScriptRoot/qa-common.ps1"
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running; no QA input will be sent.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
if (-not ('NimboFindQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace NimboFindQa {
    public static class Native {
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        public static uint OwnerPid(IntPtr hwnd) { uint pid; GetWindowThreadProcessId(hwnd,out pid); return pid; }
    }
}
'@
}
$exe=(Resolve-Path -LiteralPath (Join-Path $Package 'nimbo.exe')).Path
$Evidence=New-QaEvidence $Evidence
$scratch=New-QaScratch
$profile=Join-Path $scratch 'profile'
$run=$null; $fixture=$null
$nonce=[Guid]::NewGuid().ToString('N').Substring(0,8)
$titlePrefix="Nimbo-QA-Find-$nonce"
$needle='nimboqaneedle'
$absent='missingqaterm'
$result=[ordered]@{
    schema=1;status='running';platform='Windows x64';started_utc=[DateTime]::UtcNow.ToString('o')
    binary_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    checks=[Collections.Generic.List[object]]::new()
}

function New-FindZoomFixture($Fixture) {
    # JS only observes selection and scroll and paints an independent pass
    # signal. It never selects text, scrolls the page or makes zoom changes.
    # A fixed, untransformed CSS rectangle provides an optical zoom ruler.
    $html=@"
<!doctype html><meta charset="utf-8"><title>Nimbo QA carregando</title>
<style>
html,body{margin:0;min-height:100%;background:#b91c1c;color:white;font:22px Arial}
main{padding:24px;max-width:50%} #spacer{height:3200px}
#zoom-ruler{position:fixed;right:24px;top:80px;width:140px;height:90px;background:#d335cd}
</style>
<main><h1>Busca sintética</h1>
<p id="first">Primeira entrada: NIMBOQANEEDLE</p>
<div id="spacer" aria-hidden="true"></div>
<p id="second">Segunda entrada: nimboqaneedle</p>
<div style="height:700px" aria-hidden="true"></div></main>
<div id="zoom-ruler" aria-hidden="true"></div>
<script>
const needle='$needle', prefix='$titlePrefix';
let last='';
function publish(state,color) {
    if(last===state) return;
    last=state;
    document.documentElement.style.background=color;document.body.style.background=color;
    document.title=prefix+'-'+state;
}
function observe() {
    const s=getSelection();
    if(!s || s.rangeCount===0 || s.toString()==='') {publish('idle','#169b59'); return;}
    if(s.toString().toLowerCase()!==needle) {publish('wrong-selection','#b91c1c'); return;}
    const raw=s.getRangeAt(0).startContainer;
    const node=raw.nodeType===1?raw:raw.parentElement;
    const first=node&&node.closest('#first');
    const second=node&&node.closest('#second');
    if(first && scrollY<500) publish('first','#2358ab');
    else if(second && scrollY>2000) publish('second','#b46718');
    else publish('waiting-for-scroll','#b91c1c');
}
document.addEventListener('selectionchange',observe);
window.addEventListener('scroll',observe,{passive:true});
setInterval(observe,150);
observe();
</script>
"@
    $route="/find-zoom-$nonce.html"
    $bytes=[Text.UTF8Encoding]::new($false).GetBytes($html)
    $url=$Fixture.Register($route,$bytes)
    [pscustomobject]@{
        route=$route;url=$url
        idle=[pscustomobject]@{index=1;title="$titlePrefix-idle";rgb=@(22,155,89)}
        first=[pscustomobject]@{index=2;title="$titlePrefix-first";rgb=@(35,88,171)}
        second=[pscustomobject]@{index=3;title="$titlePrefix-second";rgb=@(180,103,24)}
    }
}

function Get-OwnedWindow {
    Assert-QaAlive $run
    $handle=$run.Root.MainWindowHandle
    if ($handle -eq [IntPtr]::Zero -or [NimboFindQa.Native]::OwnerPid($handle) -ne $run.Root.Id -or
        -not $run.Root.MainWindowTitle.StartsWith($titlePrefix,[StringComparison]::Ordinal) -or
        (Get-QaWindowRect $run) -eq $null) {
        throw 'The owned synthetic fixture browser is not available.'
    }
    return $handle
}

function Send-FindQaKeys([string]$Keys) {
    $expected=Get-OwnedWindow
    if ((Focus-QaWindow $run) -ne $expected -or [NimboQa.Native]::GetForegroundWindow() -ne $expected) {
        throw 'The exact fixture browser lost foreground; refusing input.'
    }
    # The shared helper checks the foreground HWND immediately before SendKeys.
    Send-QaShortcut $run $Keys
}

function Get-FindControl([string]$Name,[switch]$Button,[switch]$IncludeHidden) {
    $window=Get-OwnedWindow
    $root=[Windows.Automation.AutomationElement]::FromHandle($window)
    $condition=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$Name)
    $nodes=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
    $accepted=@(
        for ($i=0;$i -lt $nodes.Count;$i++) {
            $node=$nodes[$i]
            if ($node.Current.ProcessId -ne $run.Root.Id) { continue }
            if ($Button -and $node.Current.ControlType -ne [Windows.Automation.ControlType]::Button) { continue }
            if (-not $IncludeHidden -and ($node.Current.IsOffscreen -or ($Button -and -not $node.Current.IsEnabled))) { continue }
            $node
        }
    )
    return $accepted
}

function Wait-FindControl([string]$Name,[switch]$Button,[switch]$Absent) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $nodes=@(Get-FindControl $Name -Button:$Button -IncludeHidden:$Absent)
            if ($Absent -and $nodes.Count -eq 0) { return }
            if (-not $Absent -and $nodes.Count -eq 1) { return }
            if ($nodes.Count -gt 1) { throw "Ambiguous exact find control: $Name" }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw "The exact find control did not reach the required state: $Name"
}

function Wait-FindEditFocus {
    # Ctrl+F must expose the real bar and focus its editable field before any
    # query is typed. Never send text to an unrelated focused window.
    Wait-FindControl 'Fechar' -Button
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        $window=Get-OwnedWindow
        if ([NimboQa.Native]::GetForegroundWindow() -ne $window) { throw 'Find window lost foreground.' }
        try {
            $focused=[Windows.Automation.AutomationElement]::FocusedElement
            if ($focused -and $focused.Current.ProcessId -eq $run.Root.Id -and
                $focused.Current.ControlType -eq [Windows.Automation.ControlType]::Edit -and
                $focused.Current.HasKeyboardFocus -and $focused.Current.IsEnabled -and -not $focused.Current.IsOffscreen) {
                # Distinguish the find field from the omnibox: the actual
                # focused edit must share the bar's horizontal row with its
                # uniquely identified Close button.
                $close=@(Get-FindControl 'Fechar' -Button)
                if ($close.Count -eq 1) {
                    $editRect=$focused.Current.BoundingRectangle
                    $closeRect=$close[0].Current.BoundingRectangle
                    if ($editRect.Width -gt 0 -and $editRect.Height -gt 0 -and
                        $closeRect.Width -gt 0 -and $closeRect.Height -gt 0 -and
                        $editRect.Left -lt $closeRect.Left -and
                        [Math]::Abs(($editRect.Top+$editRect.Height/2)-($closeRect.Top+$closeRect.Height/2)) -le [Math]::Max($editRect.Height,$closeRect.Height)/2) {
                        return
                    }
                }
            }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    throw 'The find bar did not expose a focused editable control in the owned window.'
}

function Check-FindState([string]$Name,$Page,[string]$CountLabel='') {
    $visible=Wait-QaPage $run @($Page) $TimeoutSeconds (Join-Path $Evidence "$Name.png")
    if ($CountLabel) { Wait-FindControl $CountLabel }
    $result.checks.Add([pscustomobject]@{name=$Name;status='pass';dom_title=$Page.title;count_label=$CountLabel;colour_share=$visible.colour_share;elapsed_ms=$visible.elapsed_ms})
    "ok: $Name"
}

function Measure-ZoomRuler([string]$SavePath="",[double]$Baseline=0,[double]$Min=0,[double]$Max=0) {
    $window=Get-OwnedWindow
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

function Wait-ZoomRatio([string]$Name,[double]$Baseline,[double]$Min,[double]$Max) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $width=0
    do {
        $width=Measure-ZoomRuler (Join-Path $Evidence "$Name.png") $Baseline $Min $Max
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
    $page=New-FindZoomFixture $fixture
    $run=Start-QaProcess $exe @('--profile',$profile,$page.url) $profile
    Check-FindState 'initial-page-rendered' $page.idle
    if ($fixture.Count($page.route) -lt 1) { throw 'The synthetic browser page did not reach loopback.' }

    Send-FindQaKeys '^f'
    Wait-FindEditFocus
    Send-FindQaKeys $needle
    Check-FindState 'ctrl-f-first-real-selection' $page.first '1 de 2'

    Send-FindQaKeys '{F3}'
    Check-FindState 'f3-second-selection-and-scroll' $page.second '2 de 2'
    Send-FindQaKeys '+{F3}'
    Check-FindState 'shift-f3-first-selection-and-scroll' $page.first '1 de 2'

    Send-FindQaKeys '^f'
    Wait-FindEditFocus
    Send-FindQaKeys '^a'
    Send-FindQaKeys $absent
    Check-FindState 'missing-query-clears-dom-selection' $page.idle 'Nada encontrado'
    Send-FindQaKeys '{ESC}'
    # The real bar must disappear, not just lose focus.
    Wait-FindControl 'Fechar' -Button -Absent
    $result.checks.Add([pscustomobject]@{name='escape-closes-find-bar';status='pass'})

    # The ruler is fixed in CSS pixels and not transformed by the fixture.
    # Three zoom-in steps should be roughly 1.1^3; one out should be 1.1^2;
    # reset must return to the original measured physical pixel size.
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $baseline=0
    do {
        $baseline=Measure-ZoomRuler (Join-Path $Evidence 'zoom-baseline.png')
        if ($baseline -ge 60) { break }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if ($baseline -lt 60) { throw 'Cannot establish a reliable rendered CSS ruler baseline.' }
    $result.checks.Add([pscustomobject]@{name='zoom-baseline';status='pass';width_px=$baseline})
    foreach ($i in 1..3) { Send-FindQaKeys '^=';Start-Sleep -Milliseconds 150 }
    $larger=Wait-ZoomRatio 'ctrl-equals-three-real-zoom-in-steps' $baseline 1.25 1.43
    Send-FindQaKeys '^-'
    $smaller=Wait-ZoomRatio 'ctrl-minus-real-zoom-out' $baseline 1.14 1.27
    if ($smaller -ge $larger*0.97) { throw 'Zoom-out ruler did not shrink relative to zoom-in.' }
    Send-FindQaKeys '^0'
    $null=Wait-ZoomRatio 'ctrl-zero-restores-rendered-scale' $baseline 0.94 1.06

    # Restore an actual user-selected zoom after a clean process shutdown.
    foreach ($i in 1..3) { Send-FindQaKeys '^=';Start-Sleep -Milliseconds 150 }
    $retained=Wait-ZoomRatio 'zoom-before-session-close' $baseline 1.25 1.43
    $beforeRestart=$fixture.Count($page.route)
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
    $run=Start-QaProcess $exe @('--profile',$profile) $profile
    Check-FindState 'restored-zoom-page' $page.idle
    if ($fixture.Count($page.route) -le $beforeRestart) { throw 'Restored page did not reload the fixture.' }
    $null=Wait-ZoomRatio 'restored-session-retains-optical-zoom' $retained 0.94 1.06
    Send-FindQaKeys '^0'
    $null=Wait-ZoomRatio 'restored-session-ctrl-zero' $baseline 0.94 1.06
    try { Close-QaProcess $run -RequireCleanExit } finally { $run=$null }
    $result.status='pass'
} catch {
    $result.status='fail';$result.error=$_.Exception.Message;throw
} finally {
    try { if ($run) { Close-QaProcess $run } }
    finally {
        try { if ($fixture) { $fixture.Dispose() } }
        catch { $result.status='fail';$result.error=$_.Exception.Message;throw }
        finally {
            $result.finished_utc=[DateTime]::UtcNow.ToString('o')
            $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Evidence 'find-zoom-results.json') -Encoding utf8
            Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
