# Gathers nimbo.exe and the graphics libraries it loads into one folder.
param(
    [string]$Target = "$PSScriptRoot/../target/release",
    [string]$Output = "$PSScriptRoot/../target/nimbo-windows"
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
Copy-Item -LiteralPath "$Target/nimbo.exe" $Output
foreach ($name in 'libEGL.dll', 'libGLESv2.dll') {
    $dll = Get-ChildItem "$Target/build/mozangle-*/out/$name" | Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $dll) { throw "$name was not built." }
    Copy-Item -LiteralPath $dll.FullName $Output
}
Get-ChildItem $Output | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.Name }
