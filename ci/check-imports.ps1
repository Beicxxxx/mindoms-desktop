# P0X-03a: no shipped exe or dll may import the VC++ runtime or the UCRT forwarders.
# Usage: ci/check-imports.ps1 <directory with built binaries>
param([Parameter(Mandatory = $true)][string]$Dir)
$ErrorActionPreference = 'Stop'

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$dumpbin = Get-ChildItem -Path (Join-Path $vs 'VC\Tools\MSVC') -Recurse -Filter dumpbin.exe |
    Where-Object { $_.FullName -match 'Hostx64\\x64' } | Select-Object -First 1
if (-not $dumpbin) { throw 'dumpbin.exe not found' }

$forbidden = '^(vcruntime140.*|msvcp140.*|concrt140|vcomp140|api-ms-win-crt-.*)\.dll$'
$binaries = Get-ChildItem -Path $Dir -File | Where-Object { $_.Extension -in '.exe', '.dll' }
if (-not $binaries) { throw "no binaries in $Dir" }

$failed = $false
foreach ($b in $binaries) {
    $deps = & $dumpbin.FullName /nologo /dependents $b.FullName |
        ForEach-Object { $_.Trim() } | Where-Object { $_ -match '\.dll$' }
    $bad = $deps | Where-Object { $_.ToLower() -match $forbidden }
    if ($bad) {
        Write-Host "FAIL $($b.Name) imports: $($bad -join ', ')"
        $failed = $true
    } else {
        Write-Host "ok   $($b.Name): $($deps -join ', ')"
    }
}
if ($failed) { exit 1 }
