# Publishes the public edition of Gravity on GitHub.
#
#   pwsh scripts/release.ps1 -Notes "What's new in this version"
#     Tags the current commit v<version> (from Cargo.toml) and pushes it.
#     GitHub Actions then builds the installer and makes the release
#     (.github/workflows/release.yml). Public copies of Gravity see the update
#     within a few hours.
#
#   pwsh scripts/release.ps1 -DryRun
#     Builds the public installer on this PC, signed like a real release, into
#     dist-public\. Nothing is pushed or uploaded. Don't install it on a PC that
#     has your own Gravity: both install as "Gravity Client".
#
#   pwsh scripts/release.ps1 -Test
#     Builds a test copy of the public edition into dist-test\ that installs
#     next to your own Gravity as "Gravity Client Test", with its own data
#     folder (%APPDATA%\GravityClientTest). It never updates itself.
#
# Bump the version in Cargo.toml and commit first: each version is released once.
param([string]$Notes, [switch]$DryRun, [switch]$Test)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$version = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$tag = "v$version"

if ($DryRun -or $Test) {
    if (-not $Test) {
        $key = Join-Path $env:USERPROFILE ".tauri\gravity-updater.key"
        if (-not (Test-Path $key)) { throw "No update signing key at $key" }
        $env:TAURI_SIGNING_PRIVATE_KEY = Get-Content -Raw $key
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
    }
    # The client ID the release gets from the GRAVITY_MS_CLIENT_ID variable on GitHub.
    $home_ = if ($env:GRAVITY_HOME) { $env:GRAVITY_HOME } else { Join-Path $env:APPDATA "GravityClient" }
    $settings = Join-Path $home_ "settings.json"
    if (Test-Path $settings) { $env:GRAVITY_MS_CLIENT_ID = (Get-Content -Raw $settings | ConvertFrom-Json).ms_client_id }
    # Its own build folder, so your own Gravity's build isn't redone each time.
    $env:CARGO_TARGET_DIR = Join-Path $root ($Test ? "target\public-test" : "target\public")
    $config = "tauri.public.conf.json"
    if ($Test) {
        $env:GRAVITY_TEST = "1"
        $env:GRAVITY_DATA_NAME = "GravityClientTest"
        $config = "tauri.test.conf.json"
    }
    # Like the GitHub build: no paths from this PC in the program.
    # (Encoded flags are split on 0x1F, not spaces: the folder name may have one.)
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$root=.$([char]0x1F)--remap-path-prefix=$env:USERPROFILE=~"
    Push-Location (Join-Path $root "app")
    try {
        cargo tauri build --ci --features public --config $config -- --no-default-features
        if ($LASTEXITCODE) { throw "Build failed" }
    } finally { Pop-Location }
    if ($Test) {
        $out = Join-Path $root "dist-test"
        New-Item -ItemType Directory -Force $out | Out-Null
        $setup = Get-ChildItem (Join-Path $env:CARGO_TARGET_DIR "release\bundle\nsis") -Filter "*_${version}_*-setup.exe" | Select-Object -First 1
        if (-not $setup) { throw "The build made no installer" }
        $dest = Join-Path $out "Gravity-Client-Test-Setup-$version.exe"
        Copy-Item $setup.FullName $dest -Force
        Write-Host "Test installer: $dest" -ForegroundColor Green
        return
    }
    $out = Join-Path $root "dist-public"
    & (Join-Path $PSScriptRoot "package-release.ps1") -Bundle (Join-Path $env:CARGO_TARGET_DIR "release\bundle\nsis") `
        -Out $out -UrlBase "https://github.com/etfhanstorz/gravity-client/releases/download/$tag" -Notes ($Notes ?? "Dry run")
    Write-Host "Dry run done: $out (nothing was pushed)" -ForegroundColor Green
    return
}

if (-not $Notes) { throw 'Say what''s new: -Notes "..."' }
Push-Location $root
try {
    if (git status --porcelain) { throw "Commit your changes first: the release is built from what's on GitHub" }
    if (git tag -l $tag) { throw "$tag already exists: bump the version in Cargo.toml first" }
    git tag -a $tag -m $Notes
    git push origin HEAD
    if ($LASTEXITCODE) { git tag -d $tag | Out-Null; throw "Couldn't push" }
    git push origin $tag
    if ($LASTEXITCODE) { throw "Couldn't push the tag $tag" }
    Write-Host "Pushed $tag. GitHub is building the release: https://github.com/etfhanstorz/gravity-client/actions" -ForegroundColor Green
} finally { Pop-Location }
