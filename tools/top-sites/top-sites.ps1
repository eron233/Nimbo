#Requires -Version 7.0
# Opens the public home page of each site in sites.json, first in the packaged Nimbo inside its
# AppContainer, then in Chrome, on the same Windows desktop. No sign-in, no typing, no clicks on
# the page. For each browser it records the window title, whether the browser survived, memory
# and CPU of its whole process tree, and a screenshot of the window.
# The thumbnails are also printed to the log as base64 (between @@THUMB lines), because the
# workflow's artifacts cannot be downloaded from every place that reads the results.
param(
    [Parameter(Mandatory)][string]$Package,
    [string]$Sites = "$PSScriptRoot/sites.json",
    [string]$Evidence = "$PSScriptRoot/../../target/top-sites",
    [string]$ChromeExe = 'C:/Program Files/Google/Chrome/Application/chrome.exe',
    [ValidateRange(5,60)][int]$LoadSeconds = 18,
    [ValidateRange(2,20)][int]$IdleSeconds = 5,
    [ValidateRange(640,1920)][int]$Width = 1280,
    [ValidateRange(480,1080)][int]$Height = 800,
    [int]$First = 1,
    [int]$Last = 1000,
    # Only these numbers from sites.json.
    [int[]]$Only = @(),
    # Start Nimbo with its ad and tracker blocker off (settings.json block_ads=false).
    [switch]$NoShield,
    [switch]$SkipChrome,
    # Label printed with the results, to tell runs apart in one log.
    [string]$Label = 'padrao',
    # Turn on Nimbo's diagnostic log (NIMBO_DIAGNOSTICO=1) and print its summary per site.
    [switch]$Diagnose,
    [switch]$ExclusiveDesktop,
    # Several tabs in one window instead of one site at a time: these site numbers open
    # together, each tab is visited once with Ctrl+Tab so that it loads, then memory and
    # processor use of the whole browser are measured with all of them open.
    [int[]]$Tabs = @(),
    [ValidateRange(3,30)][int]$TabSeconds = 8,
    # Experiments for the diagnostic build, after NIMBO_DIAGNOSTICO=1 (see src/diagnostics.rs).
    [string[]]$Experiment = @()
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'This drives browser windows. Use an idle exclusive Windows test desktop, then pass -ExclusiveDesktop.' }
$qa = (Resolve-Path "$PSScriptRoot/../../apps/nimbo-desktop/windows").Path
. "$qa/qa-common.ps1"
. "$qa/qa-native-picker.ps1"
. "$qa/qa-sandbox.ps1"
# The real browser, inside its box: never the laboratory mode.
Remove-Item Env:NIMBO_SEM_ISOLAMENTO -ErrorAction SilentlyContinue
if ($Diagnose) { $env:NIMBO_DIAGNOSTICO = (@('1') + $Experiment) -join ',' } else { Remove-Item Env:NIMBO_DIAGNOSTICO -ErrorAction SilentlyContinue }
if (Get-Process nimbo,chrome -ErrorAction SilentlyContinue) { throw 'Close Nimbo and Chrome before this test.' }
$nimboExe = (Resolve-Path "$Package/nimbo.exe").Path
$hasChrome = (Test-Path -LiteralPath $ChromeExe) -and -not $SkipChrome
$list = Get-Content -LiteralPath $Sites -Raw | ConvertFrom-Json
New-Item -ItemType Directory -Force $Evidence | Out-Null
$Evidence = (Resolve-Path $Evidence).Path
$scratch = New-QaScratch
$logical = [Environment]::ProcessorCount
$chromeSwitches = @('--no-first-run','--no-default-browser-check','--disable-sync','--disable-background-networking','--new-window',"--window-size=$Width,$Height",'--window-position=8,8')

function Save-QaWindow($Run, [string]$Path) {
    $handle = (Get-QaUi $Run).MainWindowHandle
    if ($handle -eq [IntPtr]::Zero) { return $null }
    try { $null = Focus-QaWindow $Run 5 } catch { }
    Start-Sleep -Milliseconds 300
    $rect = Get-QaWindowRect $Run
    if (-not $rect) { return $null }
    $image = [Drawing.Bitmap]::new($rect.Width, $rect.Height)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        $graphics.CopyFromScreen($rect.Location, [Drawing.Point]::Empty, $rect.Size)
        $image.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
        # Small JPEG for the log.
        $w = 560; $h = [int]($rect.Height * $w / $rect.Width)
        $thumb = [Drawing.Bitmap]::new($w, $h)
        $g = [Drawing.Graphics]::FromImage($thumb)
        try {
            $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.DrawImage($image, 0, 0, $w, $h)
            $codec = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
            $params = [Drawing.Imaging.EncoderParameters]::new(1)
            $params.Param[0] = [Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality, [long]55)
            $stream = [IO.MemoryStream]::new()
            $thumb.Save($stream, $codec, $params)
            return [Convert]::ToBase64String($stream.ToArray())
        } finally { $g.Dispose(); $thumb.Dispose() }
    } finally { $graphics.Dispose(); $image.Dispose() }
}

# Names that the browser gives its threads, to tell where an idle page spends the processor.
Add-Type -Namespace NimboTopSites -Name Threads -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr OpenThread(int access, bool inherit, int id);
[DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
[DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr handle, out IntPtr description);
[DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr memory);
[DllImport("ntdll.dll")] static extern int NtQueryInformationThread(IntPtr thread, int cls, out IntPtr info, int length, IntPtr returned);
public static long Start(int id) {
    IntPtr handle = OpenThread(0x0040, false, id);
    if (handle == IntPtr.Zero) return 0;
    try { IntPtr address; return NtQueryInformationThread(handle, 9, out address, IntPtr.Size, IntPtr.Zero) == 0 ? address.ToInt64() : 0; }
    finally { CloseHandle(handle); }
}
public static string Name(int id) {
    IntPtr handle = OpenThread(0x0800, false, id);
    if (handle == IntPtr.Zero) return "";
    try {
        IntPtr text;
        if (GetThreadDescription(handle, out text) < 0) return "";
        try { return Marshal.PtrToStringUni(text); } finally { LocalFree(text); }
    } finally { CloseHandle(handle); }
}
'@

function Get-ThreadTimes($Tree) {
    $times = @{}
    foreach ($record in @($Tree.processes)) {
        try {
            $p = [Diagnostics.Process]::GetProcessById([int]$record.pid)
            try {
                foreach ($t in $p.Threads) {
                    try { $times["$($record.pid)/$($t.Id)"] = $t.TotalProcessorTime.TotalMilliseconds } catch { }
                }
            } finally { $p.Dispose() }
        } catch { }
    }
    return $times
}

function Get-ThreadModule([int]$ProcessId, [int]$ThreadId) {
    $start = [NimboTopSites.Threads]::Start($ThreadId)
    if ($start -eq 0) { return '' }
    try {
        $p = [Diagnostics.Process]::GetProcessById($ProcessId)
        try {
            foreach ($m in $p.Modules) {
                $base = $m.BaseAddress.ToInt64()
                if ($start -ge $base -and $start -lt $base + $m.ModuleMemorySize) { return $m.ModuleName }
            }
        } finally { $p.Dispose() }
    } catch { }
    return ''
}

function Write-BusyThreads($Before, $After, [double]$Seconds) {
    $rows = foreach ($key in $After.Keys) {
        $spent = $After[$key] - $(if ($Before.ContainsKey($key)) { $Before[$key] } else { 0 })
        if ($spent -le 0) { continue }
        $ids = $key -split '/'
        $name = [NimboTopSites.Threads]::Name([int]$ids[1])
        # Unnamed threads: name them by the module where they started (driver, engine, system).
        if (-not $name) { $module = Get-ThreadModule ([int]$ids[0]) ([int]$ids[1]); if ($module) { $name = "(sem nome, $module)" } }
        [pscustomobject]@{ name = $(if ($name) { $name } else { '(sem nome)' }); percent = $spent / 10 / $Seconds }
    }
    # Servo starts many threads under one name; add them up.
    $rows | Group-Object name | ForEach-Object {
        [pscustomobject]@{ name = $_.Name; count = $_.Count; percent = [Math]::Round(($_.Group | Measure-Object percent -Sum).Sum, 1) }
    } | Sort-Object percent -Descending | Select-Object -First 12 | ForEach-Object {
        "linha {0,6}% {1} ({2})" -f $_.percent, $_.name, $_.count
    }
}

function Measure-Tree($Tree) {
    $p = @($Tree.processes)
    [pscustomobject]@{
        processes = $p.Count
        private_mb = [Math]::Round((($p | Measure-Object private_bytes -Sum).Sum) / 1MB, 1)
        working_set_mb = [Math]::Round((($p | Measure-Object working_set_bytes -Sum).Sum) / 1MB, 1)
        cpu_seconds = [Math]::Round((($p | Measure-Object cpu_seconds -Sum).Sum), 2)
    }
}

function Test-Site([string]$Browser, $Site) {
    $url = "https://$($Site.domain)/"
    $profile = Join-Path $scratch "$Browser-$($Site.n)"
    New-Item -ItemType Directory -Path $profile | Out-Null
    if ($Browser -eq 'nimbo' -and $NoShield) {
        [IO.File]::WriteAllText((Join-Path $profile 'settings.json'), '{"block_ads":false}')
    }
    $result = [ordered]@{ label = $Label; browser = $Browser; n = $Site.n; domain = $Site.domain; url = $url; survived = $false }
    $run = $null
    try {
        if ($Browser -eq 'nimbo') {
            $run = Start-QaProcess $nimboExe @($url) $profile
            Set-QaSandboxedBrowser $run 45
        } else {
            $run = Start-QaProcess $ChromeExe (@("--user-data-dir=$profile") + $chromeSwitches + @($url)) $profile
        }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $sized = $false
        $titles = [Collections.Generic.List[string]]::new()
        while ($clock.Elapsed.TotalSeconds -lt $LoadSeconds) {
            Assert-QaAlive $run
            $ui = Get-QaUi $run
            $ui.Refresh()
            if (-not $sized -and $ui.MainWindowHandle -ne [IntPtr]::Zero) {
                try { $null = Set-QaWindowSize $run $Width $Height; $sized = $true } catch { $result.size_error = $_.Exception.Message; $sized = $true }
            }
            $title = $ui.MainWindowTitle
            if ($title -and ($titles.Count -eq 0 -or $titles[$titles.Count-1] -ne $title)) {
                $titles.Add($title)
                if (-not $result.Contains('first_title_ms') -and $title -notmatch '^(Nova aba|Carregando|New Tab)' -and $title -ne $url) {
                    $result.first_title_ms = [int]$clock.Elapsed.TotalMilliseconds
                }
            }
            Start-Sleep -Milliseconds 400
        }
        $before = Get-QaProcessTree $run
        $threadsBefore = if ($Diagnose) { Get-ThreadTimes $before }
        $a = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $IdleSeconds
        Assert-QaAlive $run
        $after = Get-QaProcessTree $run
        $elapsed = $a.Elapsed.TotalSeconds
        if ($Diagnose) { $busy = @(Write-BusyThreads $threadsBefore (Get-ThreadTimes $after) $elapsed) }
        $m1 = Measure-Tree $before; $m2 = Measure-Tree $after
        $result.titles = @($titles.ToArray())
        $result.title = (Get-QaUi $run).MainWindowTitle
        $result.processes = $m2.processes
        $result.private_mb = $m2.private_mb
        $result.working_set_mb = $m2.working_set_mb
        $result.load_cpu_seconds = $m1.cpu_seconds
        $result.idle_cpu_core_percent = [Math]::Round(($m2.cpu_seconds - $m1.cpu_seconds) / $elapsed * 100, 1)
        $result.survived = $true
        $thumb = Save-QaWindow $run (Join-Path $Evidence ("{0:d2}-{1}-{2}.png" -f $Site.n, $Site.domain, $Browser))
        if ($thumb) { Write-Host "@@THUMB $Label-$Browser $($Site.n) $($Site.domain)"; Write-Host $thumb; Write-Host '@@END' }
        if ($Browser -eq 'nimbo') {
            # A page that stays blank may only lack a repaint: resize once and look again.
            try { $null = Set-QaWindowSize $run ($Width - 60) $Height } catch { }
            Start-Sleep -Seconds 2
            $again = Save-QaWindow $run (Join-Path $Evidence ("{0:d2}-{1}-{2}-depois.png" -f $Site.n, $Site.domain, $Browser))
            if ($again) { Write-Host "@@THUMB $Label-$Browser-depois $($Site.n) $($Site.domain)"; Write-Host $again; Write-Host '@@END' }
        }
    } catch {
        $result.error = $_.Exception.Message
        if ($run) {
            try { $result.title = (Get-QaUi $run).MainWindowTitle } catch { }
            try { $run.Root.Refresh(); if ($run.Root.HasExited) { $result.exit_code = $run.Root.ExitCode } } catch { }
        }
    } finally {
        if ($run) { try { Close-QaProcess $run } catch { $result.close_error = $_.Exception.Message } }
        if ($Browser -eq 'nimbo' -and $Diagnose) {
            Start-Sleep -Milliseconds 500
            # Windows gives an AppContainer process its own Temp, whatever TEMP says.
            $box = Join-Path $env:LOCALAPPDATA ('Packages/' + [NimboSandboxQa.Container]::Name($profile) + '/AC/Temp')
            $log = @((Join-Path $box 'nimbo-diagnostico.log'), (Join-Path $profile 'Temp/nimbo-diagnostico.log')) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
            $fatal = @((Join-Path $box 'nimbo-erro.txt'), (Join-Path $profile 'Temp/nimbo-erro.txt')) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
            if (-not $log) { $log = 'nenhum' }
            if (-not $fatal) { $fatal = 'nenhum' }
            Write-Host "@@DIAG $($Site.n) $($Site.domain)"
            if (Test-Path -LiteralPath $fatal) { Write-Host ('erro-fatal ' + (Get-Content -LiteralPath $fatal -Raw)) }
            Write-Host "-- processador por linha de execucao, pagina parada"
            $busy | ForEach-Object { Write-Host $_ }
            $timing = Join-Path $box 'nimbo-perfil.tsv'
            if (Test-Path -LiteralPath $timing) {
                Write-Host '-- perfil de tempo do motor (categoria, media ms, eventos)'
                Get-Content -LiteralPath $timing | Select-Object -Skip 1 | ForEach-Object {
                    $c = $_ -split "`t"
                    if ($c.Count -ge 9) { [pscustomobject]@{ line = "$($c[0].Trim()) $($c[4].Trim()) $($c[8].Trim())"; total = [double]$c[4] * [double]$c[8] } }
                } | Sort-Object total -Descending | Select-Object -First 20 | ForEach-Object { Write-Host ("perfil {0,9:n0} ms total  {1}" -f $_.total, $_.line) }
            } else { Write-Host 'sem perfil de tempo' }
            if (Test-Path -LiteralPath $log) {
                $lines = @(Get-Content -LiteralPath $log)
                $requests = @($lines | Where-Object { $_ -match '^\s*\d+ pedido ' })
                $probe = @($lines | Where-Object { $_ -match 'nimbo-sonda' })
                $other = @($lines | Where-Object { $_ -notmatch '^\s*\d+ pedido ' -and $_ -notmatch 'nimbo-sonda' })
                Write-Host "linhas=$($lines.Count) pedidos=$($requests.Count) outras=$($other.Count)"
                $other | Select-Object -First 80 | ForEach-Object { Write-Host $_ }
                Write-Host '-- sonda: chamadas mais repetidas da pagina'
                $probe | Select-Object -Last 72 | ForEach-Object { Write-Host $_ }
                Write-Host '-- primeiros pedidos'
                $requests | Select-Object -First 12 | ForEach-Object { Write-Host $_ }
                Write-Host '-- ultimos pedidos'
                $requests | Select-Object -Last 12 | ForEach-Object { Write-Host $_ }
            } else { Write-Host 'sem log' }
            Write-Host '@@ENDDIAG'
        }
        # Never leave a browser behind for the next site.
        Get-Process nimbo,chrome -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill($true) } catch { } }
        Start-Sleep -Milliseconds 500
    }
    Write-Host ('@@RESULT ' + ($result | ConvertTo-Json -Compress -Depth 4))
    return [pscustomobject]$result
}

function Test-Tabs([string]$Browser, $Chosen) {
    $urls = @($Chosen | ForEach-Object { "https://$($_.domain)/" })
    $profile = Join-Path $scratch "$Browser-abas"
    New-Item -ItemType Directory -Path $profile | Out-Null
    $result = [ordered]@{ label = $Label; browser = $Browser; mode = 'abas'; tabs = $urls.Count; domains = @($Chosen | ForEach-Object domain); survived = $false }
    $run = $null
    try {
        if ($Browser -eq 'nimbo') {
            $run = Start-QaProcess $nimboExe $urls $profile
            Set-QaSandboxedBrowser $run 45
        } else {
            $run = Start-QaProcess $ChromeExe (@("--user-data-dir=$profile") + $chromeSwitches + $urls) $profile
        }
        Start-Sleep -Seconds $LoadSeconds
        Assert-QaAlive $run
        try { $null = Set-QaWindowSize $run $Width $Height } catch { }
        # Nimbo loads a tab when it is first shown; Chrome loads them all at once. Showing
        # each tab once gives both the same pages in memory.
        for ($i = 0; $i -lt $urls.Count; $i++) {
            Send-QaShortcut $run '^{TAB}'
            Start-Sleep -Seconds $TabSeconds
            Assert-QaAlive $run
        }
        Start-Sleep -Seconds 5
        $before = Get-QaProcessTree $run
        $a = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds ($IdleSeconds * 2)
        Assert-QaAlive $run
        $after = Get-QaProcessTree $run
        $m1 = Measure-Tree $before; $m2 = Measure-Tree $after
        $result.processes = $m2.processes
        $result.private_mb = $m2.private_mb
        $result.working_set_mb = $m2.working_set_mb
        $result.load_cpu_seconds = $m1.cpu_seconds
        $result.idle_cpu_core_percent = [Math]::Round(($m2.cpu_seconds - $m1.cpu_seconds) / $a.Elapsed.TotalSeconds * 100, 1)
        $result.title = (Get-QaUi $run).MainWindowTitle
        $result.survived = $true
        $thumb = Save-QaWindow $run (Join-Path $Evidence "abas-$Browser.png")
        if ($thumb) { Write-Host "@@THUMB $Label-$Browser abas $($urls.Count)"; Write-Host $thumb; Write-Host '@@END' }
    } catch {
        $result.error = $_.Exception.Message
    } finally {
        if ($run) { try { Close-QaProcess $run } catch { $result.close_error = $_.Exception.Message } }
        Get-Process nimbo,chrome -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill($true) } catch { } }
        Start-Sleep -Milliseconds 500
    }
    Write-Host ('@@RESULT ' + ($result | ConvertTo-Json -Compress -Depth 4))
    return [pscustomobject]$result
}

$results = [Collections.Generic.List[object]]::new()
try {
    if ($Tabs.Count -gt 0) {
        $chosen = @($list.sites | Where-Object { $Tabs -contains $_.n })
        $results.Add((Test-Tabs 'nimbo' $chosen))
        if ($hasChrome) { $results.Add((Test-Tabs 'chrome' $chosen)) }
    } else {
    foreach ($site in @($list.sites | Where-Object { $_.n -ge $First -and $_.n -le $Last -and ($Only.Count -eq 0 -or $Only -contains $_.n) })) {
        $results.Add((Test-Site 'nimbo' $site))
        if ($hasChrome) { $results.Add((Test-Site 'chrome' $site)) }
    }
    }
} finally {
    [ordered]@{
        ranking = $list.ranking; left_out = $list.left_out
        machine = [ordered]@{ os = [Environment]::OSVersion.VersionString; logical_processors = $logical; chrome = $(if ($hasChrome) { (Get-Item -LiteralPath $ChromeExe).VersionInfo.FileVersion } else { $null }) }
        nimbo_sha256 = (Get-FileHash -LiteralPath $nimboExe -Algorithm SHA256).Hash
        load_seconds = $LoadSeconds; idle_seconds = $IdleSeconds; window = "${Width}x$Height"
        results = $results.ToArray()
    } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Evidence "results-$Label.json") -Encoding utf8
    Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
}
