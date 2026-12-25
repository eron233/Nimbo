#Requires -Version 7.0
# Verify the current portable package contract without launching any executable.
[CmdletBinding()]
param(
    [string]$Package = "$PSScriptRoot/../target/nimbo-windows"
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$expected = @('nimbo.exe', 'libEGL.dll', 'libGLESv2.dll')
$root = Get-Item -LiteralPath $Package -ErrorAction Stop
if (-not $root.PSIsContainer -or ($root.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Portable package must be a real directory, not a link.'
}
$actual = @(Get-ChildItem -LiteralPath $root.FullName -Force)
if ($actual.Count -ne 4) { throw 'Portable package must contain exactly three binaries and sha256.json.' }
foreach ($item in $actual) {
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        $item.Name -cnotin ($expected + 'sha256.json')) {
        throw "Unexpected portable package entry: $($item.Name)"
    }
}
$manifestFile = Get-Item -LiteralPath (Join-Path $root.FullName 'sha256.json')
if ($manifestFile.Length -gt 16KB) { throw 'Portable package manifest exceeds 16 KiB.' }
$manifest = Get-Content -LiteralPath $manifestFile.FullName -Raw | ConvertFrom-Json -AsHashtable
if ($manifest.architecture -cne 'windows-x86_64' -or @($manifest.files).Count -ne 3) {
    throw 'Portable package manifest architecture or inventory is invalid.'
}
$seen = @()
$verified = @(foreach ($entry in $manifest.files) {
    if ($entry.name -isnot [string] -or $entry.name -cnotin $expected -or $entry.name -cin $seen) {
        throw 'Manifest names must be unique, exact package binary basenames.'
    }
    if ($entry.sha256 -isnot [string] -or $entry.sha256 -cnotmatch '^[0-9A-Fa-f]{64}$' -or
        ($entry.bytes -isnot [int] -and $entry.bytes -isnot [long]) -or $entry.bytes -le 0) {
        throw "Invalid size or SHA-256 for $($entry.name)."
    }
    $seen += $entry.name
    $file = Get-Item -LiteralPath (Join-Path $root.FullName $entry.name)
    $sha = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    if ($entry.bytes -ne $file.Length -or $entry.sha256 -ne $sha) {
        throw "Portable package integrity mismatch: $($entry.name)"
    }
    [pscustomobject]@{ name=$entry.name; bytes=$file.Length; sha256=$sha }
})
return [pscustomobject]@{
    architecture = 'windows-x86_64'
    manifest_sha256 = (Get-FileHash -LiteralPath $manifestFile.FullName -Algorithm SHA256).Hash
    files = @($verified)
}
