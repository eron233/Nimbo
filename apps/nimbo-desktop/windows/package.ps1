# Gathers the exact nimbo.exe and ANGLE pair from one successful Cargo build.
param(
    [string]$Target = "$PSScriptRoot/../target/release",
    [string]$Output = "$PSScriptRoot/../target/nimbo-windows",
    [string]$BuildMessages = ''
)
$ErrorActionPreference = 'Stop'

$targetPath = (Resolve-Path -LiteralPath $Target).Path
$exe = (Resolve-Path -LiteralPath (Join-Path $targetPath 'nimbo.exe')).Path
$buildRoot = (Resolve-Path -LiteralPath (Join-Path $targetPath 'build')).Path
$names = @('libEGL.dll', 'libGLESv2.dll')

function Assert-PE64([string]$Path, [bool]$Dll) {
    $file = [IO.File]::OpenRead($Path)
    $reader = [IO.BinaryReader]::new($file)
    try {
        if ($file.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5a4d) { throw "Invalid DOS header: $Path" }
        $file.Position = 0x3c
        $offset = $reader.ReadUInt32()
        if ($offset -lt 64 -or ([long]$offset + 26) -gt $file.Length) { throw "Invalid PE offset: $Path" }
        $file.Position = $offset
        if ($reader.ReadUInt32() -ne 0x00004550 -or $reader.ReadUInt16() -ne 0x8664) { throw "Not Windows x64 PE: $Path" }
        $file.Position = [long]$offset + 20
        $optionalSize = $reader.ReadUInt16()
        $characteristics = $reader.ReadUInt16()
        if ($optionalSize -lt 2 -or ([long]$offset + 24 + $optionalSize) -gt $file.Length -or
            $reader.ReadUInt16() -ne 0x020b -or ($characteristics -band 0x0002) -eq 0 -or
            [bool]($characteristics -band 0x2000) -ne $Dll) {
            throw "Invalid PE32+ image kind: $Path"
        }
    } finally { $reader.Dispose() }
}

if ($BuildMessages) {
    # Cargo emits build-script-executed even for a fresh cached dependency.
    # Never infer the active dependency from file timestamps.
    $outDirs = [Collections.Generic.List[string]]::new()
    $exes = [Collections.Generic.List[string]]::new()
    $finished = $false
    foreach ($line in Get-Content -LiteralPath $BuildMessages) {
        # Cargo warns that tools can emit arbitrary non-JSON output. Ignore that
        # output, but require explicit evidence of one successful Cargo build.
        if (-not $line.StartsWith('{')) { continue }
        try { $entry = $line | ConvertFrom-Json -ErrorAction Stop } catch { continue }
        if ($entry.reason -eq 'build-script-executed' -and $entry.package_id -match '(?:^|[#/])mozangle(?:@|\s|$)') {
            $outDirs.Add([string]$entry.out_dir)
        }
        if ($entry.reason -eq 'compiler-artifact' -and $entry.target.name -eq 'nimbo' -and
            $entry.target.kind -contains 'bin' -and -not $entry.profile.test -and $entry.executable) {
            $exes.Add([IO.Path]::GetFullPath([string]$entry.executable))
        }
        if ($entry.reason -eq 'build-finished') {
            if (-not $entry.success -or $finished) { throw 'Cargo evidence does not contain exactly one successful build.' }
            $finished = $true
        }
    }
    $selected = @($outDirs | Sort-Object -Unique)
    $builtExes = @($exes | Sort-Object -Unique)
    if (-not $finished -or $builtExes.Count -ne 1 -or
        -not [string]::Equals($builtExes[0], $exe, [StringComparison]::OrdinalIgnoreCase) -or $selected.Count -ne 1) {
        throw 'Cargo evidence does not identify the expected nimbo.exe and one mozangle output directory.'
    }
    $angle = (Resolve-Path -LiteralPath $selected[0]).Path
    $prefix = $buildRoot.TrimEnd([char[]]@('\', '/')) + [IO.Path]::DirectorySeparatorChar
    if (-not $angle.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Selected ANGLE output is outside the requested Cargo build directory.'
    }
} else {
    # Standalone packaging is allowed only when there is one unambiguous pair.
    # Cached outputs must never be mixed or picked according to clock order.
    $candidates = @(Get-ChildItem -LiteralPath $buildRoot -Directory -Filter 'mozangle-*' | ForEach-Object {
        $dir = Join-Path $_.FullName 'out'
        if ((Test-Path -LiteralPath (Join-Path $dir $names[0]) -PathType Leaf) -and
            (Test-Path -LiteralPath (Join-Path $dir $names[1]) -PathType Leaf)) { $dir }
    })
    if ($candidates.Count -ne 1) { throw 'ANGLE output is missing or ambiguous; supply -BuildMessages from the successful Cargo build.' }
    $angle = $candidates[0]
}

Assert-PE64 $exe $false
foreach ($name in $names) { Assert-PE64 (Join-Path $angle $name) $true }

# Validate all sources before touching the package directory. Preserve unrelated
# files instead of deleting them arbitrarily; an unexpected artifact is an error.
$packageNames = @('nimbo.exe') + $names + @('sha256.json')
New-Item -ItemType Directory -Force $Output | Out-Null
$outputPath = (Resolve-Path -LiteralPath $Output).Path
if (((Get-Item -LiteralPath $outputPath).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
    throw 'Package output must not be a junction or symbolic link.'
}
if ([string]::Equals($outputPath, $targetPath, [StringComparison]::OrdinalIgnoreCase) -or
    [string]::Equals($outputPath, $angle, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Package output must not be the build output directory.'
}
foreach ($item in Get-ChildItem -LiteralPath $outputPath -Force) {
    if ($item.PSIsContainer -or $item.Name -notin $packageNames -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Unexpected package entry; use a clean output folder: $($item.Name)"
    }
}
Copy-Item -LiteralPath $exe -Destination (Join-Path $outputPath 'nimbo.exe') -Force
foreach ($name in $names) {
    Copy-Item -LiteralPath (Join-Path $angle $name) -Destination (Join-Path $outputPath $name) -Force
}
$files = @(foreach ($name in @('nimbo.exe') + $names) {
    $file = Get-Item -LiteralPath (Join-Path $outputPath $name)
    @{ name=$name; bytes=$file.Length; sha256=(Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash }
})
@{ architecture='windows-x86_64'; files=$files } | ConvertTo-Json -Depth 4 |
    Set-Content -LiteralPath (Join-Path $outputPath 'sha256.json') -Encoding utf8
Get-ChildItem -LiteralPath $outputPath | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.Name }
