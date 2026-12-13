# Packs a built public installer for a GitHub release: renames it and writes
# latest.json, which the public edition's updater reads. Used by the release
# workflow (.github/workflows/release.yml) and by release.ps1 -DryRun.
#
#   pwsh scripts/package-release.ps1 -Bundle <nsis folder> -Out <folder> -UrlBase <download url> [-Notes "..."]
param(
    [Parameter(Mandatory)] [string]$Bundle,
    [Parameter(Mandatory)] [string]$Out,
    [Parameter(Mandatory)] [string]$UrlBase,
    [string]$Notes = ""
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$version = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

$setup = Get-ChildItem $Bundle -Filter "*_${version}_*-setup.exe" | Select-Object -First 1
if (-not $setup) { throw "No installer for $version in $Bundle" }
$sig = "$($setup.FullName).sig"
if (-not (Test-Path $sig)) { throw "No signature next to $($setup.Name): was TAURI_SIGNING_PRIVATE_KEY set?" }

New-Item -ItemType Directory -Force -Path $Out | Out-Null
$name = "Gravity-Client-Setup-$version.exe"
Copy-Item $setup.FullName (Join-Path $Out $name) -Force
Copy-Item $sig (Join-Path $Out "$name.sig") -Force

$platform = [ordered]@{
    signature = (Get-Content -Raw $sig).Trim()
    url       = "$($UrlBase.TrimEnd('/'))/$name"
}
$latest = [ordered]@{
    version   = $version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    platforms = [ordered]@{
        "windows-x86_64"      = $platform
        "windows-x86_64-nsis" = $platform
    }
}
# UTF-8 without a BOM.
[IO.File]::WriteAllText((Join-Path $Out "latest.json"), ($latest | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
Write-Host "Packed $name and latest.json in $Out"
