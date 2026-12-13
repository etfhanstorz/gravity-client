# Builds Gravity Client and installs or updates it.
#
# First time: builds the installer and runs it without any clicks. It puts
# Gravity in %LOCALAPPDATA%\Gravity Client (no admin needed), adds it to the
# Start menu and the desktop, and lists it in Settings > Apps > Installed apps.
#
# After that: builds only the app and swaps it into the installed folder, which
# takes seconds instead of packing and running a whole installer.
#
#   pwsh scripts/install.ps1             (install or update, then open Gravity)
#   pwsh scripts/install.ps1 -Full       (always go through the installer)
#   pwsh scripts/install.ps1 -NoInstall  (only build the installer)
#   -FromGravity: Gravity's own Update button. Once the build is done it asks
#   Gravity to close instead of waiting for you to close it.
# Needs Tauri's packaging tool once: cargo install tauri-cli --version "^2" --locked
param([switch]$NoInstall, [switch]$Full, [switch]$FromGravity)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$clock = [Diagnostics.Stopwatch]::StartNew()

if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    Write-Host "Installing Tauri's packaging tool (one time, a few minutes)..."
    cargo install tauri-cli --version "^2" --locked
    if ($LASTEXITCODE) { throw "Couldn't install tauri-cli" }
}

# Where the installer put Gravity, if it's installed.
function Get-InstalledExe {
    $key = Get-ChildItem HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall -ErrorAction SilentlyContinue |
        Get-ItemProperty | Where-Object DisplayName -eq "Gravity Client" | Select-Object -First 1
    if (-not $key) { return $null }
    $exe = Join-Path $key.InstallLocation.Trim('"') "gravity-client.exe"
    if (Test-Path $exe) { return $exe } else { return $null }
}

# Keeps the version Windows shows under Installed apps in step with Cargo.toml.
function Set-InstalledVersion {
    $line = Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "(.+)"' | Select-Object -First 1
    if (-not $line) { return }
    $key = Get-ChildItem HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall -ErrorAction SilentlyContinue |
        Where-Object { (Get-ItemProperty $_.PSPath).DisplayName -eq "Gravity Client" } | Select-Object -First 1
    if ($key) { Set-ItemProperty $key.PSPath DisplayVersion $line.Matches[0].Groups[1].Value }
}

# Gravity can't be replaced while it's open: wait for you to close it.
# (From Gravity's Update button, ask it to close first.)
function Wait-GravityClosed {
    if ($FromGravity) {
        Get-Process "Gravity Client", gravity-client -ErrorAction SilentlyContinue |
            ForEach-Object { [void]$_.CloseMainWindow() }
        $until = (Get-Date).AddSeconds(15)
        while ((Get-Process "Gravity Client", gravity-client -ErrorAction SilentlyContinue) -and (Get-Date) -lt $until) {
            Start-Sleep -Milliseconds 300
        }
    }
    $shown = $false
    while (Get-Process "Gravity Client", gravity-client -ErrorAction SilentlyContinue) {
        if (-not $shown) { Write-Host "Close Gravity to finish (waiting)..." -ForegroundColor Yellow; $shown = $true }
        Start-Sleep -Milliseconds 500
    }
}

function Invoke-Build([string[]]$extra) {
    Push-Location (Join-Path $root "app")
    try { cargo tauri build @extra; if ($LASTEXITCODE) { throw "Build failed" } }
    finally { Pop-Location }
}

$installed = Get-InstalledExe
if ($installed -and -not $Full -and -not $NoInstall) {
    Invoke-Build @("--no-bundle")
    Wait-GravityClosed
    Copy-Item (Join-Path $root "target\release\gravity-client.exe") $installed -Force
    Set-InstalledVersion
    Write-Host ("Updated Gravity in {0:0}s" -f $clock.Elapsed.TotalSeconds) -ForegroundColor Green
    Start-Process $installed
    return
}

Invoke-Build @()
$setup = Get-ChildItem (Join-Path $root "target\release\bundle\nsis") -Filter "*-setup.exe" |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $setup) { throw "No installer was made" }
Write-Host "Installer: $($setup.FullName)"
if ($NoInstall) { return }

Wait-GravityClosed
# /S: install without the wizard.
Start-Process $setup.FullName -ArgumentList "/S" -Wait
$installed = Get-InstalledExe
Write-Host ("Installed Gravity in {0:0}s" -f $clock.Elapsed.TotalSeconds) -ForegroundColor Green
if ($installed) { Start-Process $installed }
