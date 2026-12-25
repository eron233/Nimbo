#Requires -Version 7.0
# Opens the packaged browser on a real Windows desktop and checks what reaches the screen.
# The page starts red and its script paints it green, so green proves layout, script and drawing.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke",
    [int]$TimeoutSeconds = 60
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'The Windows smoke requires Windows.' }
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running.' }
. "$PSScriptRoot/qa-http-fixture.ps1"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -Namespace Nimbo -Name Native -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
'@
New-Item -ItemType Directory -Force $Evidence | Out-Null
$Evidence = (Resolve-Path $Evidence).Path
$exe = (Resolve-Path "$Package/nimbo.exe").Path
$scratch = Join-Path ([IO.Path]::GetTempPath()) "nimbo-smoke-$PID"
New-Item -ItemType Directory $scratch | Out-Null
$html = @'
<!doctype html><meta charset="utf-8"><title>Nimbo no Windows</title>
<body style="margin:0;background:#ff0000;font:48px sans-serif">
<p>Nimbo no Windows</p><script>document.body.style.background = "#00c853"</script>
'@

# Saves the screen and returns the share of it that has the page's final colour.
function Save-Screen([string]$Name) {
    $area = [Windows.Forms.SystemInformation]::VirtualScreen
    $image = [Drawing.Bitmap]::new($area.Width, $area.Height)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        $graphics.CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
        $image.Save((Join-Path $Evidence $Name))
        $green = 0; $total = 0
        for ($y = 0; $y -lt $image.Height; $y += 8) {
            for ($x = 0; $x -lt $image.Width; $x += 8) {
                $total++
                $pixel = $image.GetPixel($x, $y)
                if ($pixel.R -lt 12 -and [Math]::Abs($pixel.G - 200) -lt 12 -and [Math]::Abs($pixel.B - 83) -lt 12) { $green++ }
            }
        }
        return $green / $total
    } finally { $graphics.Dispose(); $image.Dispose() }
}

$clock = [Diagnostics.Stopwatch]::StartNew()
$errors = Join-Path $Evidence 'stderr.txt'
$fixture = $null
$nimbo = $null
try {
    $fixture = New-QaHttpFixture
    $route = '/smoke.html'
    $url = $fixture.Register($route,[Text.UTF8Encoding]::new($false).GetBytes($html))
    $nimbo = Start-Process $exe -ArgumentList '--profile', ('"' + (Join-Path $scratch 'profile') + '"'), $url -PassThru -RedirectStandardError $errors
    $null = $nimbo.Handle # Keeps the exit code readable after the process ends.
    $share = 0
    while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds -and -not $nimbo.HasExited) {
        $share = Save-Screen 'page.png'
        if ($share -gt 0.25) { break }
        Start-Sleep -Milliseconds 500
    }
    if ($nimbo.HasExited) { throw "Nimbo closed by itself with code $($nimbo.ExitCode)." }
    if ($fixture.Count($route) -lt 1) { throw 'The screen sample did not come from the HTTP fixture.' }
    if ($share -le 0.25) { throw "The page did not reach the screen: green share $([Math]::Round($share, 3))." }
    # A small copy in the log, for reviews without access to the artifact storage.
    $full = [Drawing.Image]::FromFile((Join-Path $Evidence 'page.png'))
    $small = [Drawing.Bitmap]::new($full, 640, [int](640 * $full.Height / $full.Width))
    $bytes = [IO.MemoryStream]::new()
    $small.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
    $full.Dispose(); $small.Dispose()
    "screenshot: $([Convert]::ToBase64String($bytes.ToArray()))"
    "ok: page on screen after $([Math]::Round($clock.Elapsed.TotalSeconds, 1)) s; green share $([Math]::Round($share, 3))"

    Start-Sleep -Seconds 3
    $all = @(Get-Process nimbo)
    $private = ($all | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
    "ok: $($all.Count) processes, $([Math]::Round($private)) MiB private memory (hosted runner, not reference hardware)"

    # The window buttons must be reachable. Maximized windows hide a frame of a few pixels.
    $nimbo.Refresh()
    $rect = [Nimbo.Native+Rect]::new()
    if (-not [Nimbo.Native]::GetWindowRect($nimbo.MainWindowHandle, [ref]$rect)) { throw 'The window has no position.' }
    $screen = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $where = "window $($rect.Left),$($rect.Top) to $($rect.Right),$($rect.Bottom); screen $($screen.Width)x$($screen.Height)"
    if ($rect.Left -lt $screen.Left - 12 -or $rect.Top -lt $screen.Top - 12 -or
        $rect.Right -gt $screen.Right + 12 -or $rect.Bottom -gt $screen.Bottom + 12) { throw "Outside the screen: $where" }
    "ok: fits the screen: $where"

    if (-not $nimbo.CloseMainWindow()) { throw 'Nimbo has no main window to close.' }
    if (-not $nimbo.WaitForExit(15000)) { throw 'Nimbo did not close when asked.' }
    if ($nimbo.ExitCode -ne 0) { throw "Nimbo closed with code $($nimbo.ExitCode)." }
    Start-Sleep -Seconds 2
    if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'Page processes outlived the browser.' }
    'ok: closed cleanly, no process left behind'

    # A browser that is killed must take its pages along.
    $nimbo = Start-Process $exe -ArgumentList '--profile', ('"' + (Join-Path $scratch 'profile') + '"'), $url -PassThru
    $clock.Restart()
    while (@(Get-Process nimbo -ErrorAction SilentlyContinue).Count -lt 2) {
        if ($clock.Elapsed.TotalSeconds -gt $TimeoutSeconds) { throw 'No page process started.' }
        Start-Sleep -Milliseconds 200
    }
    $nimbo.Kill($false)
    Start-Sleep -Seconds 2
    if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'Page processes survived a killed browser.' }
    'ok: a killed browser takes its pages along'
    [ordered]@{url=$url; requests=$fixture.Count($route); sha256=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.UTF8Encoding]::new($false).GetBytes($html)))} |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Evidence 'smoke-fixture.json') -Encoding utf8
} finally {
    try {
        if (Test-Path $errors) { Get-Content $errors -Tail 40 }
    } finally { try {
        if ($nimbo -and -not $nimbo.HasExited) { $nimbo.Kill($true) }
    } finally { try {
        if ($fixture) { $fixture.Dispose() }
    } finally {
        Remove-Item -Recurse -Force $scratch -ErrorAction SilentlyContinue
    } } }
}
