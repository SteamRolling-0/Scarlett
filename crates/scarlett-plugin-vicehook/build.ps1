$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $RepoRoot

cargo build --release -p scarlett-plugin-vicehook
if ($LASTEXITCODE -ne 0) {
    throw "Cargo build failed with exit code $LASTEXITCODE"
}

$Artifact = Join-Path $RepoRoot "target\release\scarlett_plugin_vicehook.dll"
$Destination = "D:\fox\vodka\mods"

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
Copy-Item -Force $Artifact (Join-Path $Destination "Scarlett.asi")

Write-Host "Successfully built D:\fox\vodka\mods\Scarlett.asi" -ForegroundColor Green
