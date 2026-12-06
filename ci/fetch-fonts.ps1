# Download the fonts that ship in the installer (they never go into Git; plan section 3).
# Usage: ci/fetch-fonts.ps1 -Out <dir> [-Require]
#
# Inter: pinned release and SHA-256 below (SIL OFL 1.1).
# vivo Sans: its licence allows shipping it with an app but not on its own, and the official
# page publishes no stable download link, so the URL and SHA-256 come from the repository
# variables VIVO_SANS_URL and VIVO_SANS_SHA256 (set them after downloading the official
# archive and checking its licence). Font files are copied unchanged: no subsetting or
# renaming (licence terms). Without -Require a missing vivo Sans is a warning and the
# installer falls back to Microsoft YaHei; with -Require (release builds) it is an error.
param(
    [Parameter(Mandatory = $true)][string]$Out,
    [switch]$Require
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$InterUrl = 'https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip'
$InterSha256 = '9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e'

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("mindoms-fonts-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force -Path $Out, $work | Out-Null
$licences = Join-Path $Out 'licenses'
New-Item -ItemType Directory -Force -Path $licences | Out-Null

function Get-Verified([string]$Name, [string]$Url, [string]$Sha256) {
    $zip = Join-Path $work "$Name.zip"
    try {
        Invoke-WebRequest -Uri $Url -OutFile $zip -UseBasicParsing
    } catch {
        throw "${Name}: download failed from $Url ($($_.Exception.Message))"
    }
    $got = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant()
    if ($got -ne $Sha256.ToLowerInvariant()) {
        throw "${Name}: SHA-256 mismatch. Expected $Sha256, got $got. Do not ship an unverified font."
    }
    $dir = Join-Path $work $Name
    Expand-Archive -Path $zip -DestinationPath $dir -Force
    return $dir
}

function Test-LicenceName([string]$n) {
    return $n -match '(?i)(licen[cs]e|ofl|copying|readme|协议|许可|授权)'
}

# ---- Inter ------------------------------------------------------------------------------
$inter = Get-Verified 'Inter' $InterUrl $InterSha256
foreach ($f in 'InterVariable.ttf', 'InterVariable-Italic.ttf') {
    $src = Get-ChildItem -Path $inter -Recurse -File -Filter $f | Select-Object -First 1
    if (-not $src) { throw "Inter: $f is missing from the release archive" }
    Copy-Item $src.FullName (Join-Path $Out $f)
}
New-Item -ItemType Directory -Force -Path (Join-Path $licences 'Inter') | Out-Null
Copy-Item (Join-Path $inter 'LICENSE.txt') (Join-Path $licences 'Inter\LICENSE.txt')
Write-Host 'Inter 4.1: ok'

# ---- vivo Sans --------------------------------------------------------------------------
$vivoUrl = $env:VIVO_SANS_URL
$vivoSha = $env:VIVO_SANS_SHA256
if ([string]::IsNullOrWhiteSpace($vivoUrl) -or [string]::IsNullOrWhiteSpace($vivoSha)) {
    $msg = 'vivo Sans: VIVO_SANS_URL and VIVO_SANS_SHA256 are not set (repository variables). ' +
        'Download the official archive, check its licence, then set both variables.'
    if ($Require) { throw $msg }
    Write-Host "::warning::$msg The installer is built without vivo Sans; Chinese text falls back to Microsoft YaHei."
} else {
    $vivo = Get-Verified 'vivoSans' $vivoUrl $vivoSha
    $fonts = Get-ChildItem -Path $vivo -Recurse -File | Where-Object { $_.Extension -in '.ttf', '.otf', '.ttc' }
    if (-not $fonts) { throw 'vivo Sans: the archive contains no font files' }
    foreach ($f in $fonts) { Copy-Item $f.FullName (Join-Path $Out $f.Name) }
    $docs = Get-ChildItem -Path $vivo -Recurse -File | Where-Object { Test-LicenceName $_.Name }
    if (-not $docs) {
        throw 'vivo Sans: no licence file found in the archive; the licence requires shipping it'
    }
    New-Item -ItemType Directory -Force -Path (Join-Path $licences 'vivo Sans') | Out-Null
    foreach ($d in $docs) { Copy-Item $d.FullName (Join-Path $licences "vivo Sans\$($d.Name)") }
    Write-Host "vivo Sans: ok ($($fonts.Count) font files)"
}

# Hashes of what ships, so a release can be checked against the official files.
$sums = Get-ChildItem -Path $Out -File | Where-Object { $_.Extension -in '.ttf', '.otf', '.ttc' } |
    Sort-Object Name | ForEach-Object {
        "$((Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLowerInvariant())  $($_.Name)"
    }
Set-Content -Path (Join-Path $Out 'SHA256SUMS.txt') -Value $sums -Encoding utf8
Remove-Item -Recurse -Force $work
