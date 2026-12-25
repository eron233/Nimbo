# Synthetic, isolated fixtures for Windows package assembly. No binary executes.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ("nimbo-package-test-" + [Guid]::NewGuid())
New-Item -ItemType Directory $root | Out-Null
try {
    $target = Join-Path $root 'release'
    $active = Join-Path $target 'build/mozangle-current/out'
    $stale = Join-Path $target 'build/mozangle-stale/out'
    $output = Join-Path $root 'package'
    $messages = Join-Path $root 'cargo.jsonl'
    New-Item -ItemType Directory $active, $stale -Force | Out-Null

    function New-SyntheticPE([string]$Path, [UInt16]$Machine, [bool]$Dll, [byte]$Tag) {
        # Minimal headers only; these are deliberately not runnable programs.
        $data = [byte[]]::new(512)
        $data[0] = 0x4d; $data[1] = 0x5a
        [BitConverter]::GetBytes([UInt32]128).CopyTo($data, 0x3c)
        [BitConverter]::GetBytes([UInt32]0x00004550).CopyTo($data, 128)
        [BitConverter]::GetBytes($Machine).CopyTo($data, 132)
        [BitConverter]::GetBytes([UInt16]240).CopyTo($data, 148)
        $flags = if ($Dll) { [UInt16]0x2002 } else { [UInt16]0x0002 }
        [BitConverter]::GetBytes($flags).CopyTo($data, 150)
        [BitConverter]::GetBytes([UInt16]0x020b).CopyTo($data, 152)
        $data[511] = $Tag
        [IO.File]::WriteAllBytes($Path, $data)
    }
    function New-BuildMessages([string]$OutDir, [bool]$Success = $true, [string]$Exe = "$target/nimbo.exe") {
        @(
            @{ reason='build-script-executed'; package_id='registry+https://github.com/rust-lang/crates.io-index#mozangle@0.7.1'; out_dir=$OutDir } | ConvertTo-Json -Compress
            @{ reason='compiler-artifact'; target=@{ name='nimbo'; kind=@('bin') }; profile=@{ test=$false }; executable=$Exe } | ConvertTo-Json -Compress -Depth 4
            @{ reason='compiler-artifact'; target=@{ name='nimbo'; kind=@('bin') }; profile=@{ test=$true }; executable="$target/deps/nimbo-test.exe" } | ConvertTo-Json -Compress -Depth 4
            @{ reason='build-finished'; success=$Success } | ConvertTo-Json -Compress
        ) | Set-Content -LiteralPath $messages -Encoding utf8
    }
    function Assert-Rejected([scriptblock]$Action, [string]$Label) {
        $rejected = $false
        try { & $Action } catch { $rejected = $true }
        if (-not $rejected) { throw "$Label was not rejected" }
    }

    New-SyntheticPE "$target/nimbo.exe" 0x8664 $false 1
    New-SyntheticPE "$active/libEGL.dll" 0x8664 $true 2
    New-SyntheticPE "$active/libGLESv2.dll" 0x8664 $true 3
    New-SyntheticPE "$stale/libEGL.dll" 0x8664 $true 4
    New-SyntheticPE "$stale/libGLESv2.dll" 0x8664 $true 5
    # Both stale DLLs are newer, irrespective of which active build Cargo used.
    foreach ($dll in Get-ChildItem -LiteralPath $stale) { $dll.LastWriteTime = (Get-Date).AddDays(1) }
    New-BuildMessages $active
    & "$PSScriptRoot/package.ps1" -Target $target -Output $output -BuildMessages $messages
    foreach ($name in 'libEGL.dll', 'libGLESv2.dll') {
        if ((Get-FileHash "$output/$name").Hash -ne (Get-FileHash "$active/$name").Hash) {
            throw "Cargo-selected ANGLE pair not retained: $name"
        }
    }
    $inventory = Get-Content -LiteralPath "$output/sha256.json" -Raw | ConvertFrom-Json
    if (@($inventory.files).Count -ne 3) { throw 'Manifest does not list exactly the package binaries' }
    foreach ($file in $inventory.files) {
        if ($file.sha256 -ne (Get-FileHash -LiteralPath "$output/$($file.name)").Hash) {
            throw 'Manifest hash does not match packaged bytes'
        }
    }

    # Verify that a consumer independently rejects modified bytes, misleading
    # lengths, duplicate/path-traversal inventory, extra files and missing DLLs.
    $verified = & "$PSScriptRoot/verify-package.ps1" -Package $output
    if ($verified.files.Count -ne 3) { throw 'Portable verifier did not confirm the exact binary inventory' }
    $manifestPath = Join-Path $output 'sha256.json'
    $goodManifest = Get-Content -LiteralPath $manifestPath -Raw
    $verifiedExe = Join-Path $output 'nimbo.exe'
    $goodExe = [IO.File]::ReadAllBytes($verifiedExe)
    $tamperedExe = [byte[]]$goodExe.Clone()
    $tamperedExe[511] = 255
    [IO.File]::WriteAllBytes($verifiedExe, $tamperedExe)
    Assert-Rejected { & "$PSScriptRoot/verify-package.ps1" -Package $output } 'same-size modified binary'
    [IO.File]::WriteAllBytes($verifiedExe, $goodExe)
    foreach ($mutation in 'length', 'path', 'duplicate', 'architecture') {
        $bad = $goodManifest | ConvertFrom-Json -AsHashtable
        switch ($mutation) {
            'length' { $bad.files[0].bytes += 1 }
            'path' { $bad.files[0].name = '../nimbo.exe' }
            'duplicate' { $bad.files[1].name = $bad.files[0].name }
            'architecture' { $bad.architecture = 'windows-x86' }
        }
        $bad | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $manifestPath -Encoding utf8
        Assert-Rejected { & "$PSScriptRoot/verify-package.ps1" -Package $output } "modified manifest: $mutation"
    }
    Set-Content -LiteralPath $manifestPath -Value $goodManifest.TrimEnd() -Encoding utf8
    $dll = Join-Path $output 'libEGL.dll'
    $dllBytes = [IO.File]::ReadAllBytes($dll)
    Remove-Item -LiteralPath $dll
    Assert-Rejected { & "$PSScriptRoot/verify-package.ps1" -Package $output } 'missing package DLL'
    [IO.File]::WriteAllBytes($dll, $dllBytes)
    $extra = Join-Path $output 'unexpected.dll'
    Set-Content -LiteralPath $extra -Value 'fixture'
    Assert-Rejected { & "$PSScriptRoot/verify-package.ps1" -Package $output } 'unlisted package DLL'
    Remove-Item -LiteralPath $extra
    $null = & "$PSScriptRoot/verify-package.ps1" -Package $output
    'ok: consumer verified exact manifest and rejected tampered portable package'

    Assert-Rejected { & "$PSScriptRoot/package.ps1" -Target $target -Output $output } 'ambiguous pair without Cargo output'
    New-BuildMessages $active $false
    Assert-Rejected { & "$PSScriptRoot/package.ps1" -Target $target -Output $output -BuildMessages $messages } 'failed Cargo build'
    New-BuildMessages $active $true "$root/other.exe"
    Assert-Rejected { & "$PSScriptRoot/package.ps1" -Target $target -Output $output -BuildMessages $messages } 'wrong executable'
    New-BuildMessages $active
    New-SyntheticPE "$active/libGLESv2.dll" 0x014c $true 6
    Assert-Rejected { & "$PSScriptRoot/package.ps1" -Target $target -Output $output -BuildMessages $messages } '32-bit library'
    New-SyntheticPE "$active/libGLESv2.dll" 0x8664 $true 3
    Remove-Item -LiteralPath "$active/libEGL.dll"
    Assert-Rejected { & "$PSScriptRoot/package.ps1" -Target $target -Output $output -BuildMessages $messages } 'missing selected DLL despite stale pair'
    New-SyntheticPE "$active/libEGL.dll" 0x8664 $true 2
    Set-Content -LiteralPath "$output/unexpected.txt" -Value 'fixture'
    Assert-Rejected { & "$PSScriptRoot/package.ps1" -Target $target -Output $output -BuildMessages $messages } 'unexpected package file'
    if (-not (Test-Path -LiteralPath "$output/unexpected.txt")) { throw 'An unexpected file was deleted' }
    'ok: package fixture selected a single Cargo ANGLE pair, verified PE x64/hashes, rejected failed, mixed and unexpected artifacts'
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
