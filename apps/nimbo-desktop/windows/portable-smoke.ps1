#Requires -Version 7.0
# Validate a portable package, relocate it outside Cargo, then exercise the real GUI.
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows",
    [string]$Evidence = "$PSScriptRoot/../target/smoke/portable",
    [switch]$ExclusiveDesktop
)
$ErrorActionPreference = 'Stop'
if (-not $ExclusiveDesktop) { throw 'This requires an exclusive Windows test desktop.' }
if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'The portable execution test is Windows x64 only.'
}
if (Get-Process nimbo -ErrorAction SilentlyContinue) { throw 'An existing Nimbo process is running; no QA input will be sent.' }
. "$PSScriptRoot/qa-common.ps1"
$Evidence = New-QaEvidence $Evidence
$source = (Resolve-Path -LiteralPath $Package).Path
$scratch = New-QaScratch
$testPackage = Join-Path $scratch 'Portable Nimbo folder'
$launchDirectory = Join-Path $scratch 'Unrelated working directory'
$status = [ordered]@{
    schema=1; status='running'; platform='Windows x64'
    started_utc=[DateTime]::UtcNow.ToString('o')
}
try {
    $status.source_manifest = & "$PSScriptRoot/verify-package.ps1" -Package $source
    New-Item -ItemType Directory -Path $testPackage, $launchDirectory | Out-Null
    foreach ($name in 'nimbo.exe','libEGL.dll','libGLESv2.dll','sha256.json') {
        Copy-Item -LiteralPath (Join-Path $source $name) -Destination (Join-Path $testPackage $name)
    }
    $status.relocated_manifest = & "$PSScriptRoot/verify-package.ps1" -Package $testPackage
    if ($status.source_manifest.manifest_sha256 -ne $status.relocated_manifest.manifest_sha256) {
        throw 'The relocated artifact does not match the source package.'
    }
    # Do not make Cargo or build output libraries discoverable via inherited PATH.
    # Restrict this process's PATH temporarily; no machine/user setting is changed.
    $originalPath = $env:PATH
    try {
        $env:PATH = (Join-Path $env:SystemRoot 'System32') + ';' + $env:SystemRoot
        & "$PSScriptRoot/session-smoke.ps1" -Package $testPackage -LaunchDirectory $launchDirectory -Evidence (Join-Path $Evidence 'session') -VerifyAngle -ExclusiveDesktop
    } finally { $env:PATH = $originalPath }
    $status.after_gui_manifest = & "$PSScriptRoot/verify-package.ps1" -Package $testPackage
    if ($status.after_gui_manifest.manifest_sha256 -ne $status.relocated_manifest.manifest_sha256) {
        throw 'The portable package manifest was changed by GUI usage.'
    }
    $status.status = 'pass'
    'ok: relocated portable package verified, loaded from its own binaries and used with independent working directory and synthetic profile'
} catch {
    $status.status = 'fail'
    $status.error = $_.Exception.Message
    throw
} finally {
    $status.finished_utc = [DateTime]::UtcNow.ToString('o')
    $status | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Evidence 'portable-results.json') -Encoding utf8
    Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
}
