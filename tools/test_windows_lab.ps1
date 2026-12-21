# Run from an interactive Windows x64 session, without elevation.
# Tests only synthetic local content. -IncludeHttps explicitly enables the fixed
# public HTTPS diagnostic; no public HTML is passed to any renderer.
[CmdletBinding()]
param([switch]$IncludeHttps)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitProcess) {
    throw 'Windows x64 PowerShell is required.'
}
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments, [string[]]$Expected = @())
    $output = @(& $Program @Arguments)
    $code = $LASTEXITCODE
    $output | Write-Host
    if ($code -ne 0) { throw "$Program exited with code $code" }
    foreach ($marker in $Expected) {
        if ($output -notcontains $marker) { throw "Missing evidence: $marker" }
    }
}

Push-Location -LiteralPath $root
try {
    Invoke-Checked -Program 'git' -Arguments @('rev-parse','HEAD')
    Invoke-Checked -Program 'rustc' -Arguments @('+1.85.1','-vV') -Expected @('host: x86_64-pc-windows-msvc')
    Invoke-Checked -Program 'cargo' -Arguments @('+1.85.1','test','--workspace','--locked','--offline')
    Invoke-Checked -Program 'cargo' -Arguments @('+1.85.1','build','--release','--locked','--offline','--bins')
    $desktop = Join-Path $root 'target/release/nimbo-desktop.exe'
    $probe = Join-Path $root 'target/release/nimbo-network-probe.exe'
    Invoke-Checked -Program $desktop -Arguments @('--smoke') -Expected @('Nimbo native Windows smoke: passed')
    Invoke-Checked -Program $desktop -Arguments @('--smoke','--local-page-lab') -Expected @('Nimbo local HTTP page via Win32 address: passed')
    Invoke-Checked -Program $desktop -Arguments @('--smoke','--transport-fixture-smoke') -Expected @(
        'Nimbo transport fixture via Win32 address: passed',
        'Nimbo separate renderer pixels in native state: passed',
        'Nimbo independent renderer to Win32 DIB: passed'
    )
    if ($IncludeHttps) {
        $output = @(& $probe --probe-example)
        $code = $LASTEXITCODE
        $output | Write-Host
        if ($code -ne 0 -or ($output -join ' ') -notmatch 'Nimbo HTTPS diagnostic: status=2[0-9]{2}; bytes=[1-9][0-9]*; no rendering') {
            throw 'Fixed HTTPS transport diagnostic failed.'
        }
    } else {
        Write-Host 'HTTPS diagnostic skipped (explicit opt-in required).'
    }
    foreach ($name in @('nimbo-desktop.exe','nimbo-network-probe.exe','nimbo-render-worker.exe')) {
        $file = Join-Path $root "target/release/$name"
        Write-Host "$name SHA256=$((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash)"
    }
    Write-Host 'Nimbo local acceptance: passed; NOT public navigation or sandbox approval.'
} finally {
    Pop-Location
}
