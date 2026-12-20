# Copies the Visual C++ runtime DLLs Monday needs from Visual Studio into
# target/release/vc-runtime, for the installer to ship next to the exe.
#
# Tauri's `bundleVCRuntime` leaves out VCOMP140.dll, the OpenMP runtime that
# llama.cpp needs, and fails where Visual Studio has the files but not the
# component Tauri looks for.
$ErrorActionPreference = 'Stop'

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path $vswhere)) { throw 'Visual Studio or its build tools are not installed.' }

# The newest one runs programs built with any older toolset.
$redist = & $vswhere -all -prerelease -products * -property installationPath |
    ForEach-Object { Get-ChildItem (Join-Path $_ 'VC\Redist\MSVC') -Directory -ErrorAction SilentlyContinue } |
    Where-Object { $_.Name -match '^\d+(\.\d+)+$' -and (Test-Path (Join-Path $_.FullName 'x64')) } |
    Sort-Object { [version]$_.Name } |
    Select-Object -Last 1
if (-not $redist) { throw 'No Visual C++ runtime found. Add "C++ Redistributable Update" in the Visual Studio Installer.' }

$out = Join-Path $PSScriptRoot '..\..\..\target\release\vc-runtime'
New-Item -ItemType Directory -Force $out | Out-Null
foreach ($dll in 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', 'vcomp140.dll') {
    $source = Get-ChildItem (Join-Path $redist.FullName "x64\Microsoft.VC*\$dll") | Select-Object -First 1
    if (-not $source) { throw "$dll is missing from $($redist.FullName)." }
    Copy-Item $source.FullName $out -Force
}
Write-Host "Visual C++ runtime $($redist.Name) copied."
