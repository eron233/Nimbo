# Run only in an authorized, disposable Windows validation runner.
# Downloads the locked ipc-channel release, validates the crate checksum,
# applies the local experimental patches and desktop shutdown regression, then runs the lab.
$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
if ($env:OS -ne "Windows_NT") { throw "Windows validation only" }
Set-Location $PSScriptRoot
$patches = @(
    (Join-Path $PSScriptRoot "ipc-channel-0.23.2-bootstrap.patch"),
    (Join-Path $PSScriptRoot "ipc-channel-0.23.2-content.patch"),
    (Join-Path $PSScriptRoot "ipc-channel-0.23.2-runtime.patch"),
    (Join-Path $PSScriptRoot "ipc-channel-0.23.2-shutdown.patch"),
    (Join-Path $PSScriptRoot "ipc-channel-0.23.2-router-lifecycle.patch")
)
$vendor = Join-Path $PSScriptRoot "vendor"
$destination = Join-Path $vendor "ipc-channel-0.23.2"
if (-not (Test-Path $destination)) {
    $stage = Join-Path ([IO.Path]::GetTempPath()) ("nimbo-upstream-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $stage | Out-Null
    try {
        $archive = Join-Path $stage "ipc-channel.crate"
        Invoke-WebRequest -Uri "https://static.crates.io/crates/ipc-channel/ipc-channel-0.23.2.crate" -OutFile $archive
        $expected = "65bc10d8e621bb8225c07c04b8e650c4a1b35fff5de8f5ede8facc6c795e5fcc"
        if ((Get-FileHash -Algorithm SHA256 $archive).Hash.ToLowerInvariant() -ne $expected) {
            throw "ipc-channel release checksum mismatch"
        }
        tar.exe -xf $archive -C $stage
        if ($LASTEXITCODE -ne 0) { throw "ipc-channel extraction failed" }
        $source = Join-Path $stage "ipc-channel-0.23.2"
        Push-Location $source
        try {
            foreach ($patch in $patches) {
                # Windows Git checkout may convert nested patch files to CRLF.
                # Git apply treats CR as payload recursing into extracted LF
                # sources, so normalize only the patch's line endings first.
                $normalized = Join-Path $stage ([IO.Path]::GetFileName($patch) + '.lf')
                [IO.File]::WriteAllText($normalized, [IO.File]::ReadAllText($patch).Replace("`r`n", "`n"), [Text.UTF8Encoding]::new($false))
                git -c core.autocrlf=false -c core.eol=lf apply --unidiff-zero --check $normalized
                if ($LASTEXITCODE -ne 0) { throw "ipc-channel patch mismatch" }
                git -c core.autocrlf=false -c core.eol=lf apply --unidiff-zero $normalized
                if ($LASTEXITCODE -ne 0) { throw "ipc-channel patch application failed" }
            }
        } finally { Pop-Location }
        # Match the desktop regression on the exact patched lab crate, before
        # moving it beneath the separate lab Cargo workspace.
        cargo +1.95.0 test --locked --manifest-path (Join-Path $source "Cargo.toml") --target x86_64-pc-windows-msvc --lib receiver_set_drop_drains_completed_and_pending_reads
        if ($LASTEXITCODE -ne 0) { throw "IPC receiver shutdown regression failed" }
        cargo +1.95.0 test --locked --manifest-path (Join-Path $source "Cargo.toml") --target x86_64-pc-windows-msvc --lib global_router_shutdown_does_not_start_unused_router_and_joins_active_router
        if ($LASTEXITCODE -ne 0) { throw "IPC lazy router shutdown regression failed" }
        if (-not (Test-Path $vendor)) { New-Item -ItemType Directory -Path $vendor | Out-Null }
        Move-Item -Path $source -Destination $destination
    } finally { Remove-Item -LiteralPath $stage -Recurse -Force }
} else {
    throw "Generated vendor directory already exists; retry in a fresh validation checkout"
}
cargo +1.95.0 fetch --locked --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw "locked fetch failed" }
cargo +1.95.0 test --locked --offline --target x86_64-pc-windows-msvc --lib
if ($LASTEXITCODE -ne 0) { throw "typed probe wire validation failed" }
cargo +1.95.0 run --locked --offline --target x86_64-pc-windows-msvc --bin nimbo-ipc-upstream-bootstrap-lab
if ($LASTEXITCODE -ne 0) { throw "upstream IPC bootstrap validation failed" }
cargo +1.95.0 run --locked --offline --target x86_64-pc-windows-msvc --bin runtime-safety
if ($LASTEXITCODE -ne 0) { throw "upstream IPC restricted runtime validation failed" }
