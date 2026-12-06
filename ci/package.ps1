# Build the installer from release binaries and fonts.
# Usage: ci/package.ps1 -BinDir target/release -Out dist [-RequireFonts]
param(
    [Parameter(Mandatory = $true)][string]$BinDir,
    [Parameter(Mandatory = $true)][string]$Out,
    [switch]$RequireFonts
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

$version = (Select-String -Path (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw 'cannot read the workspace version from Cargo.toml' }

$fonts = Join-Path $repo 'target\package-fonts'
if (Test-Path $fonts) { Remove-Item -Recurse -Force $fonts }
& (Join-Path $PSScriptRoot 'fetch-fonts.ps1') -Out $fonts -Require:$RequireFonts

$iscc = Get-Command iscc.exe -ErrorAction SilentlyContinue
if (-not $iscc) {
    $cands = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 7\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 7\ISCC.exe"
    ) | Where-Object { Test-Path $_ }
    if (-not $cands) {
        choco install innosetup -y --no-progress | Out-Host
        $cands = Get-ChildItem "${env:ProgramFiles(x86)}\Inno Setup*\ISCC.exe", "$env:ProgramFiles\Inno Setup*\ISCC.exe" -ErrorAction SilentlyContinue |
            ForEach-Object FullName
    }
    if (-not $cands) { throw 'Inno Setup (ISCC.exe) not found and could not be installed' }
    $iscc = @($cands)[0]
} else {
    $iscc = $iscc.Source
}

New-Item -ItemType Directory -Force -Path $Out | Out-Null
$bin = (Resolve-Path $BinDir).Path
$outAbs = (Resolve-Path $Out).Path
& $iscc "/DAppVersion=$version" "/DBinDir=$bin" "/DFontDir=$fonts" "/DRepoDir=$repo" "/DOutDir=$outAbs" `
    (Join-Path $repo 'packaging\mindoms.iss')
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
Get-ChildItem $outAbs -Filter *.exe | ForEach-Object {
    "$((Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLowerInvariant())  $($_.Name)"
} | Set-Content (Join-Path $outAbs 'SHA256SUMS.txt') -Encoding utf8
Write-Host "Installer written to $outAbs"
