# Experimental full-engine probe. Only in a disposable Windows checkout.
# This may rebuild large Servo transitive dependencies; it is separate from
# the lightweight isolation workflow and restores all temporary manifest/test edits.
param([switch]$DisposableCheckout)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT' -or -not $DisposableCheckout) { throw 'Use only with -DisposableCheckout on a disposable Windows validation runner' }
Set-Location $PSScriptRoot
# Includes the actual ipc-channel release hash and both exact patches.
./prepare-and-test.ps1
$vendor = Join-Path $PSScriptRoot 'vendor'
$desktop = (Resolve-Path "$PSScriptRoot/../..").Path
$packages = @{
    'servo' = '5de0c1cc3153484a47e50d950e9e03c2b9137e38bb18914005bdb0b141973e4f'
    'servo-constellation' = '6adad68f2692691a0e4ac3db314c3b9128aa7db3d9720974bb192d7582589323'
    'servo-base' = '05a218b318fdaa2bcea92be637866b2fe0733400e737d6dd98ab3185e287c8a3'
}
$stage = Join-Path ([IO.Path]::GetTempPath()) ('nimbo-servo-probe-' + [Guid]::NewGuid())
New-Item -ItemType Directory $stage | Out-Null
try {
    foreach ($package in $packages.Keys) {
        $archive = Join-Path $stage "$package.crate"
        $patch = Join-Path $PSScriptRoot "$package-0.9.0-probe.patch"
        $dest = Join-Path $vendor "$package-0.9.0"
        if (Test-Path $dest) { throw "Generated vendor path already exists: $dest" }
        Invoke-WebRequest -Uri "https://static.crates.io/crates/$package/$package-0.9.0.crate" -OutFile $archive
        if ((Get-FileHash -Algorithm SHA256 $archive).Hash.ToLowerInvariant() -ne $packages[$package]) { throw "Checksum mismatch: $package" }
        tar.exe -xf $archive -C $stage
        if ($LASTEXITCODE -ne 0) { throw "Extraction failed: $package" }
        $source = Join-Path $stage "$package-0.9.0"
        Push-Location $source
        try {
            $normalized = Join-Path $stage ([IO.Path]::GetFileName($patch) + '.lf')
            [IO.File]::WriteAllText($normalized, [IO.File]::ReadAllText($patch).Replace("`r`n", "`n"), [Text.UTF8Encoding]::new($false))
            git -c core.autocrlf=false -c core.eol=lf apply --unidiff-zero --check $normalized
            if ($LASTEXITCODE -ne 0) { throw "Patch mismatch: $package" }
            git -c core.autocrlf=false -c core.eol=lf apply --unidiff-zero $normalized
            if ($LASTEXITCODE -ne 0) { throw "Patch failed: $package" }
        } finally { Pop-Location }
        Move-Item -LiteralPath $source -Destination $dest
    }
} finally { Remove-Item -LiteralPath $stage -Recurse -Force }
Set-Location $desktop
$cargoPath = Join-Path $desktop 'Cargo.toml'
$lockPath = Join-Path $desktop 'Cargo.lock'
$testPath = Join-Path $desktop 'tests/servo_content_probe.rs'
if (Test-Path $testPath) { throw 'Unexpected pre-existing probe test' }
$cargoOriginal = [IO.File]::ReadAllBytes($cargoPath)
$lockOriginal = [IO.File]::ReadAllBytes($lockPath)
try {
    $manifest = [IO.File]::ReadAllText($cargoPath)
    $patches = @'
[patch.crates-io]
ipc-channel = { path = "isolation/upstream-bootstrap-lab/vendor/ipc-channel-0.23.2" }
servo = { path = "isolation/upstream-bootstrap-lab/vendor/servo-0.9.0" }
servo-constellation = { path = "isolation/upstream-bootstrap-lab/vendor/servo-constellation-0.9.0" }
servo-base = { path = "isolation/upstream-bootstrap-lab/vendor/servo-base-0.9.0" }
'@
    if (-not $manifest.Contains('[patch.crates-io]') -or -not $manifest.Contains('[dependencies]')) { throw 'Desktop manifest shape changed' }
    if (-not $manifest.Contains('servo-net = { path = "vendor/servo-net" }')) { throw 'Expected desktop Servo network patch missing' }
    # The desktop now pins ipc-channel separately for its ordinary Windows
    # shutdown fix. The disposable probe must select exactly its own pinned
    # lab dependency, never leave duplicate TOML entries or alter the desktop.
    $ipcPatch = [regex]::Match($manifest, '(?m)^ipc-channel[ \t]*=[ \t]*\{[ \t]*path[ \t]*=[ \t]*"vendor/ipc-channel"[ \t]*\}[ \t]*\r?\n')
    if (-not $ipcPatch.Success -or [regex]::Matches($manifest, '(?m)^ipc-channel[ \t]*=').Count -ne 1) {
        throw 'Expected single desktop ipc-channel path override missing'
    }
    $manifest = $manifest.Remove($ipcPatch.Index, $ipcPatch.Length)
    $manifest = $manifest.Replace('[patch.crates-io]', $patches)
    # Nested independent workspaces must not auto-join the desktop. Preserve
    # existing exclusions and all other workspace fields.
    $workspace = [regex]::Match($manifest, '(?ms)^\[workspace\][ \t]*\r?\n(?<body>.*?)(?=^\[|\z)')
    if (-not $workspace.Success) { throw 'Desktop workspace section missing' }
    $body = $workspace.Groups['body'].Value
    $required = @('isolation', 'isolation/upstream-bootstrap-lab',
        'isolation/upstream-bootstrap-lab/vendor/ipc-channel-0.23.2',
        'isolation/upstream-bootstrap-lab/vendor/servo-0.9.0',
        'isolation/upstream-bootstrap-lab/vendor/servo-base-0.9.0',
        'isolation/upstream-bootstrap-lab/vendor/servo-constellation-0.9.0')
    $existing = [regex]::Match($body, '(?m)^[ \t]*exclude[ \t]*=[ \t]*\[(?<items>[^\]\r\n]*)\][ \t]*(?<comment>#[^\r\n]*)?(?=\r?$)')
    $merged = @()
    if ($existing.Success) {
        # Accept the existing single-line literal list without interpreting
        # arbitrary TOML; refuse unsupported escapes or multiline shape.
        $items = $existing.Groups['items'].Value
        $strings = [regex]::Matches($items, '"(?<value>[^"\\]*)"')
        if ([regex]::Replace($items, '"[^"\\]*"|[\s,]', '') -ne '') { throw 'Unsupported workspace exclude list' }
        $merged = @($strings | ForEach-Object { $_.Groups['value'].Value })
    } elseif ($body -match '(?m)^[ \t]*exclude[ \t]*=') {
        throw 'Unsupported multiline workspace exclude list'
    }
    foreach ($item in $required) { if ($merged -notcontains $item) { $merged += $item } }
    $excluded = 'exclude = [' + (($merged | ForEach-Object { '"' + $_ + '"' }) -join ', ') + ']'
    if ($existing.Success) {
        if ($existing.Groups['comment'].Success) { $excluded += ' ' + $existing.Groups['comment'].Value }
        $body = $body.Substring(0, $existing.Index) + $excluded + $body.Substring($existing.Index + $existing.Length)
    } else { $body = $excluded + "`n" + $body }
    $bodyGroup = $workspace.Groups['body']
    $manifest = $manifest.Substring(0, $bodyGroup.Index) + $body + $manifest.Substring($bodyGroup.Index + $bodyGroup.Length)

    $dependencies = @'
[dependencies]
nimbo-ipc-upstream-bootstrap-lab = { path = "isolation/upstream-bootstrap-lab" }
nimbo-isolation = { path = "isolation" }
'@
    if ($manifest -match '(?m)^nimbo-isolation\s*=') {
        $dependencies = $dependencies -replace '(?m)^nimbo-isolation\s*=.*\r?\n?', ''
    }
    $manifest = $manifest.Replace('[dependencies]', $dependencies)
    $manifest += "`n[[test]]`nname = `"servo_content_probe`"`nharness = false`n"
    [IO.File]::WriteAllText($cargoPath, $manifest)
    Copy-Item -LiteralPath "$PSScriptRoot/servo-content-probe.rs" -Destination $testPath
    # Cargo may update the lock for local path substitutions/additions only.
    # Refuse unrelated dependency version/source/checksum changes even in the
    # disposable build; verify the tested engine is the exact pinned graph.
    function Get-LockIdentities([string]$Text) {
        $ignored = @('ipc-channel', 'servo', 'servo-base', 'servo-constellation',
            'nimbo-ipc-upstream-bootstrap-lab', 'nimbo-isolation')
        foreach ($stanza in [regex]::Matches($Text, '(?ms)^\[\[package\]\][ \t]*\r?\n(?<body>.*?)(?=^\[\[package\]\]|\z)')) {
            $fields = $stanza.Groups['body'].Value
            $name = [regex]::Match($fields, '(?m)^name[ \t]*=[ \t]*"([^"]+)"').Groups[1].Value
            if (-not $name -or $ignored -contains $name) { continue }
            $version = [regex]::Match($fields, '(?m)^version[ \t]*=[ \t]*"([^"]+)"').Groups[1].Value
            $source = [regex]::Match($fields, '(?m)^source[ \t]*=[ \t]*"([^"]+)"').Groups[1].Value
            $checksum = [regex]::Match($fields, '(?m)^checksum[ \t]*=[ \t]*"([^"]+)"').Groups[1].Value
            if (-not $version) { throw "Invalid Cargo.lock package stanza: $name" }
            "$name|$version|$source|$checksum"
        }
    }
    $before = @(Get-LockIdentities ([Text.Encoding]::UTF8.GetString($lockOriginal)))
    cargo +1.95.0 metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Probe dependency resolution failed' }
    $after = @(Get-LockIdentities ([IO.File]::ReadAllText($lockPath)))
    $different = @(Compare-Object -ReferenceObject $before -DifferenceObject $after)
    if ($different.Count -ne 0) {
        $different | Format-Table | Out-String | Write-Host
        throw 'Unexpected non-probe Cargo.lock dependency change'
    }
    New-Item -ItemType Directory -Force target | Out-Null
    $messages = Join-Path $desktop 'target/servo-probe-build.jsonl'
    cargo +1.95.0 build --locked --release --test servo_content_probe --message-format=json-render-diagnostics | Tee-Object -FilePath $messages | ForEach-Object {
        $line = [string]$_
        try {
            $entry = $line | ConvertFrom-Json -ErrorAction Stop
            if ($entry.reason -eq 'compiler-message' -and $entry.message.rendered) { Write-Host $entry.message.rendered }
        } catch { Write-Host $line }
    }
    $cargoExit = $LASTEXITCODE
    if ($cargoExit -ne 0) { throw "Full Servo probe build failed: $cargoExit (see target/servo-probe-build.jsonl)" }
    $entries = Get-Content -LiteralPath $messages | Where-Object { $_.StartsWith('{') } | ForEach-Object {
        try { $_ | ConvertFrom-Json -ErrorAction Stop } catch {}
    }
    $exe = @($entries | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'servo_content_probe' } | ForEach-Object { $_.executable })
    $angle = @($entries | Where-Object { $_.reason -eq 'build-script-executed' -and $_.package_id -match '(?:^|[#/])mozangle(?:@|\s|$)' } | ForEach-Object { $_.out_dir } | Sort-Object -Unique)
    if ($exe.Count -ne 1 -or -not $exe[0] -or $angle.Count -ne 1) { throw 'Ambiguous test/ANGLE build artifact' }
    $env:NIMBO_TEST_ANGLE_DIR = $angle[0]
    # Cargo normally adds built dynamic libraries to PATH when running tests.
    $env:PATH = "$($angle[0]);$($env:PATH)"
    $stdout = Join-Path $desktop 'target/servo-probe-runtime-stdout.log'
    $stderr = Join-Path $desktop 'target/servo-probe-runtime-stderr.log'
    $child = Start-Process -FilePath $exe[0] -PassThru -NoNewWindow -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    try {
        if (-not $child.WaitForExit(180000)) { $child.Kill(); throw 'Servo probe process exceeded deadline' }
        if ($child.ExitCode -ne 0) { throw "Servo probe failed: $($child.ExitCode)" }
        if (-not (Select-String -LiteralPath $stdout -SimpleMatch 'ok: actual Servo::run_content_process decoded and initialized UnprivilegedContent from the real constellation via AppContainer broker; restricted JavaScript engine init/shutdown completed; ProcessManager retained and reaped the isolated child through the actual constellation selector asynchronously; one namespace request mediated by the real allocator; bundled icon delivered separately from bootstrap; real browser resource thread fetched and delivered one loopback document' -Quiet)) {
            throw 'Servo content probe success marker missing'
        }
        if (-not (Select-String -LiteralPath $stdout -SimpleMatch 'ok: separate AppContainer engine rendered fetched HTML and verified CSS pixels plus JavaScript interaction' -Quiet)) {
            throw 'Isolated standalone document render marker missing'
        }
    } finally {
        foreach ($log in @($stdout, $stderr)) {
            if (Test-Path $log) { Get-Content -LiteralPath $log | ForEach-Object { Write-Host $_ } }
        }
    }
} finally {
    [IO.File]::WriteAllBytes($cargoPath, $cargoOriginal)
    [IO.File]::WriteAllBytes($lockPath, $lockOriginal)
    if (Test-Path $testPath) { Remove-Item -LiteralPath $testPath -Force }
}
