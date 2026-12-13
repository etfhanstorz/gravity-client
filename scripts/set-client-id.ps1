# Sets the Microsoft (Azure) client ID in Gravity's settings.json.
# Usage: .\scripts\set-client-id.ps1 -ClientId 00000000-0000-0000-0000-000000000000
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[0-9a-fA-F-]{36}$')]
    [string]$ClientId
)

$dir = if ($env:GRAVITY_HOME) { $env:GRAVITY_HOME } else { Join-Path $env:APPDATA 'GravityClient' }
$file = Join-Path $dir 'settings.json'
New-Item -ItemType Directory -Force -Path $dir | Out-Null

if (Test-Path $file) {
    $settings = Get-Content -Raw -Path $file | ConvertFrom-Json
} else {
    $settings = [pscustomobject]@{}
}
$settings | Add-Member -NotePropertyName ms_client_id -NotePropertyValue $ClientId -Force

# UTF-8 without a BOM: Gravity's JSON reader rejects a BOM.
$json = $settings | ConvertTo-Json -Depth 20
[System.IO.File]::WriteAllText($file, $json, (New-Object System.Text.UTF8Encoding $false))
Write-Host "Saved client ID to $file"
